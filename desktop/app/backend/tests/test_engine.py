"""Tests for engine.py over a real subprocess (`python engine.py serve`).

The engine is started exactly the way the desktop app starts it: with netguard on
PYTHONPATH, CONFIDE_GUARDED=1, and CONFIDE_HOME pointed at a temp dir. Requests
and replies are JSON lines. Nothing here inspects the user's text in logs.

The detector samples are short and use the "fast" preset, which needs only the
regex and/or Natasha stack (installed in the test environment); no network.
"""
import json
import os
import subprocess
import sys

import pytest

HERE = os.path.dirname(os.path.abspath(__file__))
BACKEND = os.path.dirname(HERE)
ROOT = os.path.dirname(os.path.dirname(BACKEND))
ENGINE = os.path.join(BACKEND, "engine.py")


def guarded_env(confide_home):
    env = dict(os.environ)
    guard = os.path.join(BACKEND, "netguard")
    src = os.path.join(ROOT, "src")
    anon = os.path.join(ROOT, "skills", "session-anonymizer", "scripts")
    env["PYTHONPATH"] = os.pathsep.join([guard, BACKEND, src, anon])
    env["PYTHONIOENCODING"] = "utf-8"
    env["CONFIDE_GUARDED"] = "1"
    env["CONFIDE_HOME"] = str(confide_home)
    return env


class Engine:
    def __init__(self, confide_home):
        self.p = subprocess.Popen(
            [sys.executable, ENGINE, "serve"],
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
            text=True, encoding="utf-8", env=guarded_env(confide_home), bufsize=1,
        )
        self._id = 0

    def read(self):
        line = self.p.stdout.readline()
        if not line:
            raise RuntimeError("engine closed the stream")
        return json.loads(line)

    def send(self, obj):
        self.p.stdin.write(json.dumps(obj) + "\n")
        self.p.stdin.flush()

    def request(self, cmd, **fields):
        self._id += 1
        req = {"id": self._id, "cmd": cmd}
        req.update(fields)
        self.send(req)
        return self._id

    def collect(self, rid):
        """Read events for one request until its terminal event.

        Streaming commands (detect, install) end with an "event":"done"; one-shot
        commands (hello, status) answer with a single object that has no "event".
        """
        events = []
        while True:
            ev = self.read()
            if ev.get("id") != rid:
                continue
            events.append(ev)
            if ev.get("event") == "done" or "event" not in ev:
                return events

    def wait_ready(self):
        ready = self.read()
        assert ready.get("event") == "ready", ready
        return ready

    def close(self):
        try:
            self.send({"cmd": "quit"})
        except Exception:
            pass
        try:
            self.p.wait(timeout=15)
        except subprocess.TimeoutExpired:
            self.p.kill()


@pytest.fixture()
def engine(confide_home):
    eng = Engine(confide_home)
    eng.wait_ready()
    yield eng
    eng.close()


def detect(engine, text, **fields):
    rid = engine.request("detect", text=text, **fields)
    events = engine.collect(rid)
    span_events = [e for e in events if e.get("event") == "spans"]
    done = [e for e in events if e.get("event") == "done"][-1]
    return (span_events[-1]["spans"] if span_events else []), done, events


def slices(text, spans):
    data = text.encode("utf-8")
    return [data[s:e].decode("utf-8") for s, e, _t, _src, *_ in spans]


def test_hello(engine, confide_home):
    rid = engine.request("hello")
    hello = engine.collect(rid)[0]
    assert hello.get("version")
    assert hello.get("system")
    assert os.path.abspath(hello["data"]) == os.path.abspath(str(confide_home))


def test_status_reports_layers_and_presets(engine):
    rid = engine.request("status")
    status = engine.collect(rid)[0]
    assert "regex" in status["layers"]
    assert "ru" in status["presets"] and "en" in status["presets"]
    assert status["presets"]["ru"]["fast"] == ["regex", "natasha"]


def test_detect_ru_fast_spans_and_offsets(engine):
    text = "Меня зовут Марина, я живу в Казани. Марина вернулась вчера."
    spans, done, _ = detect(engine, text, lang="ru", mode="fast")
    assert done["lang"] == "ru"
    found = slices(text, spans)
    assert "Марина" in found
    assert "Казани" in found
    # Every span must be a valid UTF-8 byte range that decodes cleanly.
    data = text.encode("utf-8")
    for start, end, _t, _src in spans:
        assert 0 <= start < end <= len(data)
        assert data[start:end].decode("utf-8")


def test_detect_en_fast_finds_email_and_date(engine):
    text = "Write to marina.petrova@example.co.uk before 12 December 2024, thank you."
    spans, done, _ = detect(engine, text, lang="en", mode="fast")
    assert done["lang"] == "en"
    found = slices(text, spans)
    assert "marina.petrova@example.co.uk" in found
    assert "12 December 2024" in found


def test_detect_en_does_not_match_obfuscated_email(engine):
    # scrubadub also matches "me at marina.petrova"; that is not an address, so no
    # EMAIL span without an "@" should appear (a DATE span is fine).
    text = "Email me at marina.petrova on Monday."
    spans, _, _ = detect(engine, text, lang="en", mode="fast")
    emails = [s for s in spans if s[2] == "EMAIL"]
    assert emails == []


def test_always_hide_masks_every_occurrence(engine):
    text = "Ivan called. Later Ivan left. Ivan again."
    spans, _, _ = detect(engine, text, lang="en", mode="fast",
                         always_hide=[{"text": "Ivan", "label": "PERSON"}])
    found = slices(text, spans)
    assert found.count("Ivan") == 3


def test_never_hide_suppresses_detection(engine):
    text = "Марина приехала из Казани. Марина вернулась."
    spans, _, _ = detect(engine, text, lang="ru", mode="fast",
                         never_hide=[{"text": "Казани"}])
    found = slices(text, spans)
    assert "Казани" not in found
    assert "Марина" in found


def test_repeated_name_is_masked_engine_side(engine):
    # A single detected PERSON should have its repeat masked too (propagation).
    text = "Марина пришла. Потом Марина ушла."
    spans, _, _ = detect(engine, text, lang="ru", mode="fast")
    found = slices(text, spans)
    assert found.count("Марина") == 2


def test_unknown_command_errors(engine):
    rid = engine.request("nonsense")
    ev = engine.collect(rid)[0]
    assert ev.get("error")


def test_done_reports_the_chain_with_counts_and_no_words(engine):
    text = "Write to marina.petrova@example.co.uk before 12 December 2024. Ivan called; Ivan left."
    rid = engine.request("detect", text=text, lang="en", mode="fast",
                         always_hide=[{"text": "Ivan", "label": "PERSON"}])
    events = engine.collect(rid)
    done = events[-1]
    steps = [s["step"] for s in done["steps"]]
    assert steps == ["list", "regex", "repeat"], steps
    by = {s["step"]: s for s in done["steps"]}
    assert by["list"]["found"] == {"PERSON": 2} and by["list"]["new"] == 2
    assert by["regex"]["status"] == "ran" and by["regex"]["found"].get("EMAIL") == 1
    assert by["regex"]["new"] >= 2 and "seconds" in by["regex"]
    layer_done = [e for e in events if e.get("event") == "layer_done"]
    assert layer_done[0]["found"] == by["regex"]["found"]
    # Types and counts only: none of the words travel in the chain.
    blob = json.dumps(done["steps"]) + json.dumps(layer_done)
    for word in ("marina", "Ivan", "December"):
        assert word not in blob


def test_a_step_that_is_not_installed_is_skipped_in_the_chain(engine):
    rid = engine.request("detect", text="Hello there.", lang="en", mode="thorough",
                         settings={"llm_engine": "llamacpp", "llm_model_path": "/nonexistent.gguf"})
    done = engine.collect(rid)[-1]
    llm = next(s for s in done["steps"] if s["step"] == "llm")
    assert llm["status"] in ("skipped", "failed") and llm["reason"]


def test_repeats_are_credited_only_for_new_occurrences(engine):
    text = "Марина пришла. Потом Марина ушла."
    rid = engine.request("detect", text=text, lang="ru", mode="fast")
    events = engine.collect(rid)
    spans = [e for e in events if e.get("event") == "spans"][-1]["spans"]
    srcs = {src for *_x, src in spans}
    assert not any(s.endswith("+repeat") for s in srcs), srcs

def test_list_replacement_applies_only_to_an_exact_span(engine):
    spans, _, _ = detect(engine, "Mira and MIRA met at the North Pier.", lang="en", mode="fast",
                         always_hide=[{"text": "Mira", "replacement": "the guest"},
                                      {"text": "North", "replacement": "south"},
                                      {"text": "North Pier"}])
    assert [s[4] for s in spans if len(s) == 5] == ["the guest", "the guest"]
    assert any(len(s) == 4 and s[1] - s[0] == len("North Pier") for s in spans)


def test_pattern_name_needs_a_matching_address(engine):
    text = "Dear Mira Vale, ask Mira Glen. Contact mira.vale+work@example.org or Mira Vale."
    spans, _, _ = detect(engine, text, lang="en", mode="fast")
    names = slices(text, [s for s in spans if s[2] == "PERSON"])
    assert names == ["Mira Vale", "Mira Vale"]


def test_auto_language_ignores_email_but_masks_it(engine):
    text = "Please email mira@example.com on 14 May or call +1 415 555 0123."
    spans, done, _ = detect(engine, text, lang="auto", mode="fast")
    assert done["lang"] == "en"
    assert "mira@example.com" in slices(text, spans)


@pytest.mark.parametrize(("text", "expected"), [
    ("Hello. Email mira@example.com on 14 May.", "en"),
    ("Please email mira@example.net on 14 May.", "en"),
    ("Visit https://example.com/para/que?os=uma", "en"),
    ("Visit www.example.com or example.com/para/os", "en"),
    ("Fale com a equipe pelo email mira@example.com", "pt"),
    ("Привет! long.address@international-example.com", "ru"),
    ("Привіт! https://example.com/and/you", "uk"),
])
def test_language_contact_tokens(text, expected):
    from engine import detect_language
    assert detect_language(text) == expected


def test_repeated_first_name_with_full_name_and_false_matches():
    import engine as backend
    for name in ("Мира Левина", "Alice Rivera"):
        first = name.split()[0]
        doc = f"{name}. {first} вышла. {first}яя {first.lower()}"
        rows = backend._repeats(doc, [(0, len(name), "PERSON", "natasha")])
        assert [doc[a:b] for a,b,*_ in rows] == [first]
        for kind, source in [("ORG", "gliner"), ("PERSON", "list")]:
            assert not backend._repeats(doc, [(0, len(name), kind, source)])


def test_scheduled_times_and_invalid_times(engine):
    doc = "Встреча в 16:30, at 09:05, at 9:30pm, в 16:30:00. Счёт 11:10, в 28:75."
    spans, _, _ = detect(engine, doc, lang="en", mode="fast")
    values = slices(doc, spans)
    assert "16:30" in values and "09:05" in values
    assert "9:30pm" in values and "16:30:00" in values
    assert "11:10" not in values and "28:75" not in values


def test_explicit_case_references_only(engine):
    doc = "Case CF-8042. Case No. #AB-90312. Дело № ЮР-2026. Parts AB-769 and CF-8042B. Case closed."
    spans, _, _ = detect(engine, doc, lang="en", mode="fast")
    values = slices(doc, [row for row in spans if row[2] == "ID"])
    assert values == ["CF-8042", "AB-90312", "ЮР-2026"]


def test_llm_full_name_given_repeats():
    import engine as backend
    doc = "Nora Fischer called. Nora replied. Norah left. Nora Bell came."
    assert [(a,b) for a,b,*_ in backend._repeats(doc, [(0,12,"PERSON","llm")])] == [(21,25)]


def test_generic_llm_terms():
    import engine as backend
    assert backend._generic_activity("Breathing exercise", "MEDICATION")
    assert backend._generic_activity("grounding techniques", "MEDICATION")
    assert backend._generic_activity("brother", "PROFESSION")
    for item in ["sertraline 50 mg", "exercise", "Nora", "breathing exercise 2 mg"]:
        assert not backend._generic_activity(item, "MEDICATION")
    assert not backend._generic_activity("Brother", "PERSON")

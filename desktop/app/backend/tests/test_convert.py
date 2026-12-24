"""Tests for convert.py: .docx/.rtf/.txt/Markdown -> Markdown, in memory.

Files are generated on the fly with the standard library (zipfile for .docx),
so the tests need no fixtures checked into the repo.
"""
import zipfile

import pytest

import convert

W = 'xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"'


def _docx(tmp_path, body_xml, numbering_xml=None, media=False, name="doc.docx"):
    path = tmp_path / name
    document = ('<?xml version="1.0" encoding="UTF-8" standalone="yes"?>'
                f"<w:document {W}><w:body>{body_xml}</w:body></w:document>")
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("word/document.xml", document)
        if numbering_xml is not None:
            z.writestr("word/numbering.xml", numbering_xml)
        if media:
            z.writestr("word/media/image1.png", b"\x89PNG\r\n")
    return str(path)


def _num_id_1():
    return ('<?xml version="1.0"?>'
            f"<w:numbering {W}>"
            '<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0">'
            '<w:numFmt w:val="decimal"/></w:lvl></w:abstractNum>'
            '<w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>'
            '<w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0">'
            '<w:numFmt w:val="bullet"/></w:lvl></w:abstractNum>'
            '<w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>'
            "</w:numbering>")


def _p(runs_xml, ppr=""):
    return f"<w:p><w:pPr>{ppr}</w:pPr>{runs_xml}</w:p>"


def _r(text, rpr=""):
    return f"<w:r><w:rPr>{rpr}</w:rPr><w:t xml:space=\"preserve\">{text}</w:t></w:r>"


def test_docx_headings_bold_list_table(tmp_path):
    body = (
        _p(_r("My Title"), '<w:pStyle w:val="Heading1"/>')
        + _p(_r("bold here", "<w:b/>"))
        + _p(_r("first point"), '<w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr>')
        + _p(_r("second point"), '<w:numPr><w:ilvl w:val="1"/><w:numId w:val="2"/></w:numPr>')
        + "<w:tbl>"
        + "<w:tr><w:tc>" + _p(_r("Header A")) + "</w:tc><w:tc>" + _p(_r("Header B")) + "</w:tc></w:tr>"
        + "<w:tr><w:tc>" + _p(_r("1")) + "</w:tc><w:tc>" + _p(_r("2")) + "</w:tc></w:tr>"
        + "</w:tbl>"
    )
    md, warnings = convert.convert(_docx(tmp_path, body, numbering_xml=_num_id_1()))

    assert "# My Title" in md
    assert "**bold here**" in md
    assert "1. first point" in md
    assert "  - second point" in md
    assert "| Header A | Header B |" in md
    assert "| --- | --- |" in md
    assert "| 1 | 2 |" in md
    assert warnings == []


def test_docx_hidden_text_dropped(tmp_path):
    body = _p(_r("visible") + _r("SECRET-HIDDEN", "<w:vanish/>"))
    md, _ = convert.convert(_docx(tmp_path, body))
    assert "visible" in md
    assert "SECRET-HIDDEN" not in md


def test_docx_images_warn(tmp_path):
    body = _p(_r("text"))
    _, warnings = convert.convert(_docx(tmp_path, body, media=True))
    assert warnings and "picture" in warnings[0].lower()


def test_docx_damaged(tmp_path):
    path = tmp_path / "broken.docx"
    path.write_bytes(b"not a zip")
    with pytest.raises(convert.ConvertError):
        convert.convert(str(path))


def test_docx_not_a_word_file(tmp_path):
    path = tmp_path / "fake.docx"
    with zipfile.ZipFile(path, "w") as z:
        z.writestr("other.xml", "<x/>")
    with pytest.raises(convert.ConvertError):
        convert.convert(str(path))


def test_rtf_unicode_escapes(tmp_path):
    # "Привет" as RTF \u escapes with the \uc1 '?' fallback after each.
    rtf = (r"{\rtf1\ansi{\fonttbl{\f0 Arial;}}\f0 "
           r"\u1055?\u1088?\u1080?\u1074?\u1077?\u1090? world\par second line}")
    path = tmp_path / "sample.rtf"
    path.write_bytes(rtf.encode("latin-1"))
    md, warnings = convert.convert(str(path))
    assert "Привет world" in md
    assert "second line" in md
    assert warnings == []


def test_rtf_uc_skip(tmp_path):
    # \uc2 means "skip 2 fallback chars" after each \uN.
    rtf = r"{\rtf1\ansi\uc2 \u1055??\u1088?? hi}"
    path = tmp_path / "uc2.rtf"
    path.write_bytes(rtf.encode("latin-1"))
    md, _ = convert.convert(str(path))
    assert "Пр hi" in md


def test_rtf_surrogate_pair_is_encodable(tmp_path):
    # An emoji outside the BMP arrives as two \u escapes forming a UTF-16
    # surrogate pair. The result must be valid UTF-8 (the engine JSON-encodes it).
    rtf = r"{\rtf1\ansi \u-10179?\u-8704? done}"
    path = tmp_path / "emoji.rtf"
    path.write_bytes(rtf.encode("latin-1"))
    md, _ = convert.convert(str(path))
    assert "\U0001F600" in md
    md.encode("utf-8")  # must not raise


def test_txt_cp1251(tmp_path):
    path = tmp_path / "cp.txt"
    path.write_bytes("Тест кодировки".encode("cp1251"))
    md, _ = convert.convert(str(path))
    assert md.strip() == "Тест кодировки"


def test_txt_utf8_bom(tmp_path):
    path = tmp_path / "bom.txt"
    path.write_bytes("\ufeffHello".encode("utf-8"))
    md, _ = convert.convert(str(path))
    assert md.startswith("Hello")


def test_txt_utf16_with_bom(tmp_path):
    path = tmp_path / "u16.txt"
    path.write_bytes("Привет мир".encode("utf-16"))
    md, _ = convert.convert(str(path))
    assert md.strip() == "Привет мир"


def test_txt_markdown_passthrough(tmp_path):
    path = tmp_path / "notes.md"
    path.write_text("# Head\n\n- a\n- b\n", encoding="utf-8")
    md, _ = convert.convert(str(path))
    assert "# Head" in md and "- a" in md


@pytest.mark.parametrize("name", ["old.doc", "old.DOC"])
def test_doc_refused(tmp_path, name):
    path = tmp_path / name
    path.write_bytes(b"junk")
    with pytest.raises(convert.ConvertError) as exc:
        convert.convert(str(path))
    assert ".doc" in str(exc.value).lower() or "docx" in str(exc.value).lower()


def test_unsupported_extension(tmp_path):
    path = tmp_path / "x.xlsx"
    path.write_bytes(b"junk")
    with pytest.raises(convert.ConvertError):
        convert.convert(str(path))


def test_pdf_without_pypdf_hint(monkeypatch, tmp_path):
    path = tmp_path / "x.pdf"
    path.write_bytes(b"%PDF-1.4")
    import builtins
    real_import = builtins.__import__

    def fake_import(name, *a, **k):
        if name == "pypdf" or name.startswith("pypdf."):
            raise ImportError("no pypdf")
        return real_import(name, *a, **k)

    monkeypatch.setattr(builtins, "__import__", fake_import)
    with pytest.raises(convert.ConvertError) as exc:
        convert.convert(str(path))
    assert "pdf" in str(exc.value).lower()

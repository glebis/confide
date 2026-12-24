## CONFIDE desktop — English interface strings.
## One file, loaded with include_str!. The UI language follows the OS unless set in Settings.

app-title = CONFIDE

## Header
offline-badge = Works offline
local-badge = Text is checked on this Mac
history-badge = No history of checked texts
online-badge = Online · downloading tools, no text is sent
how-it-works = How it works
settings = Settings
back = Back

## Home — empty
home-title = Review personal details
home-subtitle = Paste just the passage you need. A job and a town can give someone away, even without a name.
paste-placeholder = Paste text here…
drop-hint = or drop a file here ·
choose-file = choose a file
paste-from-clipboard = Paste from clipboard
formats-note = Word (.docx), PDF, RTF, Markdown or text
anonymize = Check text
language-label = Language
language-auto = detect automatically
language-auto-state = automatic
language-ready = ready
download = Download
text-placeholder = Your text
untitled = Untitled

## Home — result
your-text = Your text
source-original = Original
output-preview = Output preview
output-caption = Copy and Save use this text
review-details = Review details
review-checks = View checks
review-hint = Select text to hide matching words.
review-state = { $n } suggested
kept-note = Double underlines mark originals kept in the output.
kept-only = All flagged details are kept in the output.
masked-by-you = Masked by you
suggested = Suggested mask
kept = Kept in output
detail-index = Detail { $i } of { $n }
next-detail = Next
prev-detail = Previous
show-detail = Show original
hide-detail = Hide original
accept-mask = Keep mask
restore-mask = Mask again
keep-note = Keeping this occurrence puts the original in your output.
save-failed = Could not save this preview. Try saving again.
hide-selection = Hide selection ({ $places }) as
example = EXAMPLE
example-1 = I met
example-2 = by the sea
example-3 = in
example-4 = last spring.
example-caption = With labels
example-output = I met [Person] by the sea in [Place] last spring.
online = Downloading tools
detected = detected
clear = Clear
copy = Copy
marker-mask-selection = Mask selection
marker-mask-hint = Select missed text in this preview, then mask it.
marker-undo = Undo
marker-undo-hint = Undo the last marker edit (⌘Z / Ctrl+Z).
cut = Cut
paste = Paste
select-all = Select all
undo = Undo
save-text = Save as text file…
saving = Saving…
saved = Saved
copied = Copied
copy-failed = Could not copy. Try again.
cancel = Cancel
cancel-scan = Cancel
scanning = Looking for personal details…
scan-done = Scan finished
style-labels = Labels
style-pseudonyms = Pseudonyms
style-bars = Black bars
removed-n = { $n ->
    [one] 1 replacement
   *[other] { $n } replacements
  }
responsibility-note = Check before sharing. Personal details may remain.
mask-person = Person
mask-place = Place
mask-date = Date
mask-other = Other
mask-blackout = Black out
hide-x-as = Hide “{ $x }” ({ $places }) as
one-place = 1 place
many-places = { $n } places
also-add-to-list = Also add to My list
was-a = Was: { $kind }
keep-original = Keep original
change-label = Change label
empty-result = No personal details were found by these checks. Select anything they missed to mask it.
layers-skipped = Some checks were unavailable: { $layers }
checks-partial = Some checks didn’t run ({ $tools }). Check this draft for missed details.
checks-none-title = Nothing was checked
checks-unfinished = The check did not finish. Personal details may still be visible.
checking = Checking…
not-checked = Not checked
checks-none-body = No tool ran ({ $tools }). The output may contain personal details.
checks-none-ack = Allow unchecked export
open-downloads = Download models and tools
downloads-title = Models and tools

## Paste
paste-reply-title = Use this text as a reply?
paste-reply-body = Restore matching tokens in a reply, or start a new document. Replacing the document discards the token matches and reply draft.
paste-replace-title = Replace the current text?
paste-replace-body = You already have a result on screen. Pasting replaces it with the clipboard text and returns to the paste field.
replace = Replace

## My list
list-title = My list
list-note = These rules apply to whole words and phrases. Check each match in context.
list-encrypted-note = Encrypted here. Export creates a plain text file.
always-hide = Always hide
never-hide = Never hide
add-term = Add a word or phrase
add = Add
replacement-label = Show instead (optional)
export-list = Export
exported = List exported
wipe-list = Wipe list
wipe-title = Wipe the whole list?
wipe-body = Every word you added is removed from this computer. This cannot be undone.
wipe = Wipe
wipe-done = The list was wiped
always = Always hide
never = Never hide
empty-list = Nothing on the list yet.

## First run
setup-title = Set up CONFIDE
step-before = Before you start
step-languages = Languages
step-check = Check this computer
agreement-title = Before you start
agreement-checkbox = I have read and accept this.
agree-and-continue = Agree and continue
continue = Continue
languages-title = Which languages do you work in?
speed-title = Check this computer
speed-body = CONFIDE tests the checks on a built-in sample (never your text) to suggest a setting that fits this computer. You can change it later in Settings.
run-speed-check = Run the speed check
speed-running = Timing the checks on a sample (never your text)…
speed-result = About { $seconds } s per page
benchmark-failed = The speed check could not run. You can still use the app.
mode-fast = Fast
mode-thorough = Thorough
mode-maximum = Maximum
mode-fast-note = Mainly patterns. Many names can be missed.
mode-thorough-note = Adds name detection and a local language model.
mode-maximum-note = All checks for the selected language.
mode-size-fast = depends on installed tools
mode-size-thorough = about 3 GB of downloads
mode-size-maximum = about 6 GB of downloads
mode-about = about
mode-estimate-pending = time estimate unavailable
minutes = min
seconds = s

## Settings
settings-title = Settings
settings-save-close = Save & close
settings-save-error = Could not save settings. Try again.
insert-sample = Insert sample text
settings-sample-title = Sample text
settings-sample-note = All details are fictional. Use this to try checking text and restoring tokens.
settings-sample-text = On 14 May 2025, Mira Levin (case CF-8042) called from Berlin. Her brother Alex Levin will join the next session on 21 May at 16:30. Mira asked us to send the breathing exercise to mira.levin@example.com. If she misses the call, reach Alex at +1 202-555-0148. Keep the exercise instructions unchanged.
settings-sample-copy = Copy sample
settings-sample-open = Open in editor
settings-sample-copied = Sample copied
settings-sample-busy = The editor already has a document. You can still copy the sample.
settings-languages = Languages
settings-text-language = Text language
settings-mode = How thoroughly to check
settings-mode-fast = Fast — the quick pattern checks
settings-mode-thorough = Thorough — adds a local language model
settings-mode-maximum = Maximum — every check available
settings-mode-note = Fast relies mostly on patterns and may miss names. Additional checks take time and depend on installed tools.
settings-style = Replacement style
settings-llm = Local language model
settings-updates = Updates
settings-updates-note = This build has no automatic update check.
check-for-updates = Show version
up-to-date = Version { $version }
llm-llamacpp = llama.cpp (recommended)
llm-ollama = Ollama
llm-applefm = Apple Intelligence (this Mac)
settings-interface = Interface language
interface-system = Same as the system
advanced = Advanced · individual tools
tool-install = Install
tool-installed = Ready
tool-missing = Not installed
tool-installed-size = Ready · { $size } on this computer
tool-missing-size = Not installed · about { $size } to download
tool-remove = Remove
removing = Removing…
uninstall-title = Remove { $tool }?
uninstall-body = This deletes the { $size } that Confide downloaded for { $tool }. Checks that use it stop running until you install it again, which needs the internet.
uninstall-done = { $tool } removed, { $size } freed
uninstall-failed = Some of { $tool } could not be removed
size-under-mb = under 1 MB
size-mb = { $n } MB
size-gb = { $n } GB
install-title = Install { $tool }?
install-body = This downloads files from the internet once. Until then, { $tool } is not used. Do you want to install it now?
install-body-size = This downloads about { $size } from the internet once. Until then, { $tool } is not used. Do you want to install it now?
install = Install
installing = Installing…
install-done = { $tool } is ready
install-failed = { $tool } could not be installed
close = Close

## How it works
how-title = How it works
how-step-1-title = 1. Add your text
how-step-1-body = Paste only the passage you need. Pick its language or let Confide detect it. Checks run on this computer.
how-step-2-title = 2. Check for personal details
how-step-2-body = Patterns find emails and phone numbers. Optional models look for names and context. If a check fails, retry it or review a clearly marked draft.
how-step-3-title = 3. Review and adjust
how-step-3-body = Click an ink mark to inspect it. Keep original puts that detail back in the output. Select a missed word to mask all whole-word matches.
how-step-4-title = 4. Copy or save
how-step-4-body = Read the right pane line by line. Copy and Save use that text. Need to put details back later? Choose Tokens before exporting and keep the document open. CONFIDE keeps no history of checked texts. Settings and saved rules persist. Copies can remain on the clipboard and in exported files.
markdown-title = What is Markdown?
markdown-body = Markdown is plain text with a few simple marks for headings and lists. It opens in any text editor and in many note apps, and stays readable as is.
cannot-title = What it cannot do
cannot-1 = Old Word files (.doc) — save them as .docx first.
cannot-2 = Scans and photos — the text inside an image cannot be read.
cannot-3 = A missed nickname can reveal a person. Removing too much can change their meaning. Review each occurrence and ask what the reader already knows.
engine-error = The background engine is not running.
retry = Try again
new-text = New text

## Scan this computer
scan-title = Already installed elsewhere?
scan-note = Looks for tools on this computer without changing them or going online.
scan-button = Scan this computer
scan-running = Scanning…
scan-nothing = Nothing usable found. You can install the tools below.
scan-failed = The scan stopped: { $error }
found-use = Use this
found-in-use = In use
found-use-instead = Already on this computer — use it
found-used = { $tool } now uses the copy found on this computer.

## Processing chain
step-list = My list
step-repeat = Repeats
step-manual = You
step-zero-new = 0 new
step-not-run = didn't run
step-did-not-run = Did not run.
step-waiting = Waiting.
step-nothing = Found nothing.
step-found = { $n } found ({ $kinds }), { $new } new
step-show-all = Show all
found-by = Found by: { $steps }

## Local reply restoration
style-tokens = Tokens
no-tokens = No reversible masks yet. Select text to mask it. Custom replacements and blackouts cannot be restored.
pending-note = Personal details may still be visible.
restore-reply = Restore a reply
token-help = Copy or save to enable reply restoration. Keep the document open.
reply-memory = Keep this document open to restore tokens.
back-review = Back to review
reply-input = Edited text or AI reply
reply-placeholder = Paste the reply with its tokens here…
restore-help = Use a reply to this document. Numbers can repeat after restarting Confide. Check each match before copying.
private-preview = Private preview
restored-note = Double underlines show where personal details returned.
matches = Matching tokens · { $n }
restore-warning = Restoring will show personal details on this screen. Other text stays as pasted.
no-matches = No matching tokens. Check that the reply kept the complete tokens, including brackets. Labels and pseudonyms cannot be restored.
restore-show = Restore and show details
hide-details = Hide details
copy-private = Copy private text
copied-private = Copied with personal details

## Appearance and localised analysis
switch-light = Switch to light mode
switch-dark = Switch to dark mode
theme-title = Theme
theme-system = System
theme-light = Light
theme-dark = Dark
language-en = English
language-ru = Russian
language-uk = Ukrainian
language-fr = French
language-de = German
language-it = Italian
language-es = Spanish
language-pl = Polish
language-nl = Dutch
language-pt = Portuguese
language-other = Other languages
file-documents = Documents
file-text = Text
name-regex = Pattern checks
name-natasha = Russian names (natasha)
name-pdf = PDF reading
name-gliner = Names in many languages (GLiNER)
name-presidio = Microsoft Presidio
name-philter = Philter
name-opf = OpenAI privacy filter
name-llm = Local language model
step-engine = Detection engine
step-error = Check failed
step-no-response = The language model did not answer.
step-local-ollama = Only on-device Ollama models are allowed.
list-too-short = Use at least two letters.
list-write-error = Could not save the encrypted list. Check storage and keychain access.
list-wipe-error = Could not remove the encrypted list or key.
file-unsupported = Use a Word (.docx), PDF, RTF or text file.
file-damaged = Could not open this document. It may be damaged or password-protected.
file-pdf-missing = PDF support is not installed yet. Open Settings to add it.
file-scan = This PDF has no readable text. It may be a scan.
file-unreadable = This file could not be read.
scan-too-old = Python { $version } is too old
scan-model-missing = Model { $model } has not been downloaded
scan-parts-missing = Missing components · { $parts }
scan-not-found = Not found
scan-no-models = No models downloaded
scan-cloud-only = Only cloud models found. They send text off this computer.
scan-no-server = llama-server not found
scan-no-gguf = No .gguf model found
scan-unusable = Unavailable

## Detail types
kind-person = a name
count-person = { $n ->
    [one] name
   *[other] names
  }
kind-location = a place
count-location = { $n ->
    [one] place
   *[other] places
  }
kind-org = an organization
count-org = { $n ->
    [one] organization
   *[other] organizations
  }
kind-address = an address
count-address = { $n ->
    [one] address
   *[other] addresses
  }
kind-phone = a phone number
count-phone = { $n ->
    [one] phone number
   *[other] phone numbers
  }
kind-email = an email address
count-email = { $n ->
    [one] email address
   *[other] email addresses
  }
kind-url = a link
count-url = { $n ->
    [one] link
   *[other] links
  }
kind-date = a date
count-date = { $n ->
    [one] date
   *[other] dates
  }
kind-age = an age
count-age = { $n ->
    [one] age
   *[other] ages
  }
kind-medication = a medication
count-medication = { $n ->
    [one] medication
   *[other] medications
  }
kind-profession = a profession
count-profession = { $n ->
    [one] profession
   *[other] professions
  }
kind-id = an ID
count-id = { $n ->
    [one] ID
   *[other] IDs
  }
kind-blackout = a blacked-out part
count-blackout = { $n ->
    [one] blacked-out part
   *[other] blacked-out parts
  }
kind-other = a detail
count-other = { $n ->
    [one] detail
   *[other] details
  }
review-masked = { $n } masked by you
review-kept = { $n } kept

## Local check progress and recovery
reading-file = Reading the document on this computer.
checking-start = Preparing the local checks for this text.
checking-patterns = Looking for patterns such as phone numbers and email addresses.
checking-gliner = Looking for names and places with GLiNER.
checking-natasha = Looking for Russian names with Natasha.
checking-model = Checking the surrounding text with the local language model.
checking-tool = Running { $tool } on this computer.
checking-finish = Collecting the results and matching repeated details.
steps-count = Checks finished · { $n } of { $total }
check-cancelled = Check cancelled
checks-incomplete = Some checks didn't run
partial-explain = Personal details may still be visible. Fix the issue and retry, or review the partial draft yourself.
retry-checks = Retry checks
retry-install = Reinstall…
review-partial = Review partial draft
review-manual = Review manually
draft-preview = Incomplete draft

## Field guide
guide-start = Overview
guide-glossary = Glossary
guide-tools = Tools & sources
guide-process = From notes to a draft
guide-why = Who could recognise them?
guide-clue = “[Person-1] is the only puppet maker on the island. They want to work fewer evenings.”
guide-less = “[Person-1] wants to work fewer evenings.”
guide-risk = A neighbour might recognise the speaker from the job and the island. Which words do you need to ask a follow-up question?
guide-lesson = The goal is still clear. Start with this shorter version when you prepare your prompt.
guide-trim = Remove the clues
guide-undo = Compare with the first draft
guide-files = Before opening a file
guide-formats = Use text, Markdown, RTF, DOCX or a PDF with selectable text. Convert .doc files first. Text inside images is skipped.
chat-title = A follow-up in ChatGPT
chat-1 = 1. Decide what can leave
chat-body-1 = Try the fictional prompt on the right. For real work, check permission and your organisation’s rules. Share only the minimum. If unsure, keep the text local.
chat-2 = 2. Copy the reviewed excerpt
chat-body-2 = Start with a short excerpt. Choose Tokens, review the whole output and copy it. Keep Confide open. In ChatGPT, start a new chat, select Temporary if available and paste the reviewed text.
chat-3 = 3. Return to Confide
chat-body-3 = Choose Restore a reply. Paste the answer, reveal the matches and check who did what. Copy private text puts real details on the clipboard.
chat-example = Fictional practice prompt
chat-prompt = Write one open question for [Person-demo], who wants to work fewer evenings. Keep [Person-demo] exactly as written. Do not invent details.
copy-sample = Copy example prompt
sample-copied = Fictional prompt copied
chat-answer = A possible reply
chat-answer-body = “[Person-demo], what would you like to do with a free evening?”
chat-private = Where the data goes
chat-private-body = OpenAI receives what you send. Temporary chats stay out of history and training while temporary. A safety copy may remain for up to 30 days. [Person-demo] works only in this example.
terms-privacy = Who is identifiable?
terms-review = Reading the marks
term-1 = Direct identifier
def-1 = A detail that can point straight to someone, such as a personal email address.
term-2 = Quasi-identifier
def-2 = An indirect clue. A job, town and age together can single out a person.
term-3 = Re-identification
def-3 = Connecting the remaining clues to a real person using other information.
term-4 = Pseudonymisation
def-4 = Replacing a name with a stand-in. The same person can still be linked across sentences.
term-5 = Anonymity
def-5 = A reader cannot reasonably work out who the person is. Confide cannot guarantee this.
term-6 = Mask and label
def-6 = An ink mark hides a flagged detail on screen. Labels put a category like [Person] in the exported text.
term-7 = Token
def-7 = A numbered replacement such as [Person-1]. Only exported tokens can be restored while this document stays open.
term-8 = False negative
def-8 = A detail the checks missed. Select it in the source to hide matching words.
term-9 = False positive
def-9 = A harmless word flagged by mistake. Keep original makes that occurrence visible in the output.
term-10 = Markdown
def-10 = Plain text with symbols for headings or emphasis. Those symbols remain in the copied text.
tools-detectors = What finds the clues
tools-note = Language and mode determine the checks. View checks shows which ones ran on your text.
tools-reading = Local models & reading
browser-note = Links marked ↗ open a website in your browser. Confide sends no document text with them.
tool-phone = Checks number patterns and regional formats.
tool-natasha = Finds names, places and organisations in Russian.
tool-gliner = Looks for named details across languages. Unusual spelling can escape detection.
tool-presidio = Combines rules with recognisers for personal data.
tool-philter = Looks for identifiers in English clinical writing.
tool-opf = A local model for spotting personal details in text.
tool-llama = Runs a downloaded language model locally.
tool-ollama = Runs language models. Choose a local model for Confide.
tool-apple = An on-device option on supported Macs.
tool-confide = Project methods, tests and limitations.
tool-nist = Research on reducing re-identification risk.
tool-chat = How ChatGPT handles history and training.
link-error = Could not open your browser.
list-load-error = Couldn’t read My list. Check keychain access and try again. Your saved list won’t be overwritten.
retry-list = Read list again
installed-retry = Installed. Retry checks to use it.
chat-restore = Restore the fictional name
chat-restored = “Mira, what would you like to do with a free evening?”
chat-mask = Show the token again
style-document-note = Choose a default. For reversible replacements, select Tokens when reviewing a document.
recheck-settings = Check this document again
conversion-partial = This file contains images or unreadable pages. Only extracted text is included in the review and export.

rotate-key = Rotate key
rotate-title = Rotate the key for My list?
rotate-body = This replaces the key on this device. Older encrypted copies will no longer open with the new key.
rotate-done = List key rotated
rotate-failed = Rotation incomplete. Retry before relying on the new key.
retry-add = Retry
list-add-error = Rule not saved. Your list is unchanged. Check storage and keychain access, then retry.
mask-list-error = Masked in this document only. The rule could not be saved.

qwen-size = Download { $size } GB from Hugging Face ({ $provider })?
qwen-terms = Check the results manually. Larger models need more memory.
qwen-agree = Download model
qwen-switch = Switch to Qwen after installation. Keep the existing model.
qwen-import = Local Ollama import needs { $space } GB. Ollama keeps its copy until removed.
qwen-folder = Choose folder…
qwen-reset = Use default
qwen-default = Default location on this Mac · llama.cpp
qwen-external = Qwen will use llama.cpp in this folder. Keep the drive connected. Remove the model file manually.
qwen-runtime = If needed, llama.cpp (18 MB) downloads from GitHub to this Mac.

qwen-auto = Auto
qwen-custom = Selected local model

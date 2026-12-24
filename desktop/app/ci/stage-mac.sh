#!/bin/bash
# Internal staging only. No signing or distribution.
set -euo pipefail
cd "$(dirname "$0")/../.."
test "$(uname -sm)" = "Darwin arm64"
export LC_ALL=C
build="$(mktemp -d "$PWD/stage.XXXXXX")"
contents="$build/CONFIDE.app/Contents"
r="$contents/Resources"
mkdir -p "$r/app/backend/netguard" "$r/src/confide_eval/detectors" "$r/skills/session-anonymizer/scripts" "$contents/MacOS"
archive="$build/python.tar.gz"
if [[ -n "${PYTHON_ARCHIVE:-}" ]]; then
 cp "$PYTHON_ARCHIVE" "$archive"
else
 curl --fail --show-error --location --retry 2 -o "$archive" 'https://github.com/astral-sh/python-build-standalone/releases/download/20260211/cpython-3.11.14%2B20260211-aarch64-apple-darwin-install_only_stripped.tar.gz'
fi
echo "d5f10f6fdc6f4afb5d251578edb89d8c0ece8f9f56e38b0019e2a94e8f0f4852  $archive" | shasum -a 256 -c - >&2
# The interpreter ships with non-code data that cannot live in Frameworks.
tar xzf "$archive" -C "$r"
cp app/desktop/target/release/confide "$contents/MacOS/"
cp app/desktop/assets/icon/icon.icns "$r/CONFIDE.icns"
cp LICENSE app/desktop/assets/fonts/OFL.txt "$r/"
cp -R app/backend/locked "$r/app/backend/"
cp app/backend/{engine,convert,scan,install,components}.py "$r/app/backend/"
cp app/backend/netguard/sitecustomize.py "$r/app/backend/netguard/"
cp skills/session-anonymizer/scripts/{anonymize,ru_age}.py "$r/skills/session-anonymizer/scripts/"
cp src/confide_eval/{__init__,paths}.py "$r/src/confide_eval/"
cp src/confide_eval/detectors/{__init__,run_llm_detector,run_detectors}.py "$r/src/confide_eval/detectors/"
version=$(sed -n 's/^version = "\(.*\)"/\1/p' app/desktop/Cargo.toml | head -1)
cat > "$contents/Info.plist" <<PLIST
<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>CFBundleName</key><string>CONFIDE</string>
<key>CFBundleIdentifier</key><string>community.salient.confide</string>
<key>CFBundleExecutable</key><string>confide</string>
<key>CFBundleIconFile</key><string>CONFIDE.icns</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>CFBundleShortVersionString</key><string>$version</string>
<key>CFBundleVersion</key><string>$version</string>
<key>LSMinimumSystemVersion</key><string>14.0</string>
<key>NSHighResolutionCapable</key><true/>
</dict></plist>
PLIST
plutil -lint "$contents/Info.plist" >&2
echo "$contents"

#!/bin/bash
# Builds Slate.app signed with Developer ID, notarizes and staples it, and writes it into a notarized build/release/Slate.dmg.
#
# Environment:
#   VERSION           version to stamp, e.g. 1.2.0
#   BUILD_NUMBER      build number, default 1
#   NOTARY_KEY_ID     App Store Connect API key ID
#   NOTARY_KEY_PATH   that key (.p8), default ~/.appstoreconnect/private_keys/AuthKey_<key ID>.p8
#   NOTARY_ISSUER_ID  its issuer ID, default the issuer_id in ~/.asc/config.json
# The Developer ID Application certificate of team TEAM_ID must be in the keychain.
set -euo pipefail

TEAM_ID=744TW57D7X

: "${VERSION:?set VERSION, e.g. 1.2.0}"
: "${NOTARY_KEY_ID:?set NOTARY_KEY_ID}"
: "${NOTARY_KEY_PATH:=$HOME/.appstoreconnect/private_keys/AuthKey_$NOTARY_KEY_ID.p8}"
: "${NOTARY_ISSUER_ID:=$(plutil -extract issuer_id raw -o - "$HOME/.asc/config.json" 2>/dev/null || true)}"
: "${NOTARY_ISSUER_ID:?set NOTARY_ISSUER_ID}"

cd "$(dirname "$0")/.."
out=build/release
archive="$out/Slate.xcarchive"
app="$archive/Products/Applications/Slate.app"
rm -rf "$out"

xcodebuild archive \
	-project Slate.xcodeproj \
	-scheme Slate \
	-configuration Release \
	-destination 'generic/platform=macOS' \
	-derivedDataPath "$out/DerivedData" \
	-archivePath "$archive" \
	CODE_SIGN_STYLE=Manual \
	CODE_SIGN_IDENTITY="Developer ID Application" \
	DEVELOPMENT_TEAM="$TEAM_ID" \
	OTHER_CODE_SIGN_FLAGS=--timestamp \
	MARKETING_VERSION="$VERSION" \
	CURRENT_PROJECT_VERSION="${BUILD_NUMBER:-1}"

codesign --verify --strict --deep --verbose=2 "$app"

notarize() {
	xcrun notarytool submit "$1" \
		--key "$NOTARY_KEY_PATH" \
		--key-id "$NOTARY_KEY_ID" \
		--issuer "$NOTARY_ISSUER_ID" \
		--wait \
		--output-format json > "$out/notarize.json"
	local status id
	status=$(plutil -extract status raw -o - "$out/notarize.json")
	if [ "$status" != "Accepted" ]; then
		id=$(plutil -extract id raw -o - "$out/notarize.json")
		xcrun notarytool log "$id" --key "$NOTARY_KEY_PATH" --key-id "$NOTARY_KEY_ID" --issuer "$NOTARY_ISSUER_ID" >&2
		echo "notarization of $1: $status" >&2
		exit 1
	fi
}

ditto -c -k --keepParent "$app" "$out/notarize.zip"
notarize "$out/notarize.zip"
xcrun stapler staple "$app"
spctl --assess --type execute --verbose "$app"

# The disk image holds the stapled app and a link to /Applications to drag it onto.
identity=$(security find-identity -v -p codesigning | awk -v team="($TEAM_ID)" '/Developer ID Application/ && index($0, team) { print $2; exit }')
dmg="$out/Slate.dmg"
mkdir "$out/dmg"
ditto "$app" "$out/dmg/Slate.app"
ln -s /Applications "$out/dmg/Applications"
hdiutil create -volname Slate -srcfolder "$out/dmg" -fs HFS+ -format UDZO -ov "$dmg"
codesign --sign "$identity" --timestamp "$dmg"
notarize "$dmg"
xcrun stapler staple "$dmg"
spctl --assess --type open --context context:primary-signature --verbose "$dmg"
echo "$dmg"

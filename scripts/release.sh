#!/bin/bash
# Builds Slate.app signed with Developer ID, notarizes and staples it, writes it into a notarized build/release/Slate.dmg,
# and writes build/release/appcast.xml, the Sparkle feed that offers that disk image to installed copies of Slate.
#
# Environment:
#   VERSION           version to stamp, e.g. 1.2.0; the release must be tagged v$VERSION on GitHub, where the appcast points
#   BUILD_NUMBER      build number Sparkle compares to tell a newer release, default VERSION
#   SPARKLE_KEY_PATH  file holding the EdDSA private key that signs updates, default the key generate_keys put in the keychain
#   NOTARY_KEY_ID     App Store Connect API key ID
#   NOTARY_KEY_PATH   that key (.p8), default ~/.appstoreconnect/private_keys/AuthKey_<key ID>.p8
#   NOTARY_ISSUER_ID  its issuer ID, default the issuer_id in ~/.asc/config.json
# The Developer ID Application certificate of team TEAM_ID must be in the keychain.
set -euo pipefail

TEAM_ID=744TW57D7X
REPOSITORY=JINZIPING/slate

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
: "${BUILD_NUMBER:=$VERSION}"
identity=$(security find-identity -v -p codesigning | awk -v team="($TEAM_ID)" '/Developer ID Application/ && index($0, team) { print $2; exit }')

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
	CURRENT_PROJECT_VERSION="$BUILD_NUMBER"

# Notarization needs every executable in Sparkle signed with Developer ID and the hardened runtime, innermost first, then the app again.
sparkle="$app/Contents/Frameworks/Sparkle.framework"
sign() {
	codesign --force --sign "$identity" --options runtime --timestamp "$@"
}
sign "$sparkle/Versions/B/XPCServices/Installer.xpc"
sign --preserve-metadata=entitlements "$sparkle/Versions/B/XPCServices/Downloader.xpc"
sign "$sparkle/Versions/B/Autoupdate"
sign "$sparkle/Versions/B/Updater.app"
sign "$sparkle"
sign --preserve-metadata=entitlements,requirements,flags "$app"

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
dmg="$out/Slate.dmg"
mkdir "$out/dmg"
ditto "$app" "$out/dmg/Slate.app"
ln -s /Applications "$out/dmg/Applications"
hdiutil create -volname Slate -srcfolder "$out/dmg" -fs HFS+ -format UDZO -ov "$dmg"
codesign --sign "$identity" --timestamp "$dmg"
notarize "$dmg"
xcrun stapler staple "$dmg"
spctl --assess --type open --context context:primary-signature --verbose "$dmg"

# The appcast offers only this release; Sparkle installs it over any copy with a lower build number.
signature=$("$out/DerivedData/SourcePackages/artifacts/sparkle/Sparkle/bin/sign_update" ${SPARKLE_KEY_PATH:+--ed-key-file "$SPARKLE_KEY_PATH"} "$dmg")
minimum=$(plutil -extract LSMinimumSystemVersion raw -o - "$app/Contents/Info.plist")
cat > "$out/appcast.xml" <<XML
<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
	<channel>
		<title>Slate</title>
		<item>
			<title>Slate $VERSION</title>
			<link>https://github.com/$REPOSITORY/releases/tag/v$VERSION</link>
			<pubDate>$(LC_ALL=C date -u "+%a, %d %b %Y %H:%M:%S +0000")</pubDate>
			<sparkle:version>$BUILD_NUMBER</sparkle:version>
			<sparkle:shortVersionString>$VERSION</sparkle:shortVersionString>
			<sparkle:minimumSystemVersion>$minimum</sparkle:minimumSystemVersion>
			<enclosure url="https://github.com/$REPOSITORY/releases/download/v$VERSION/Slate.dmg" type="application/octet-stream" $signature/>
		</item>
	</channel>
</rss>
XML
echo "$dmg"
echo "$out/appcast.xml"

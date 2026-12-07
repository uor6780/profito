#!/usr/bin/env bash
# Run after `tauri android init` (CI does; gen/android is generated, not committed): lets the WebView reach the computer over the LAN.
set -euo pipefail
cd "$(dirname "$0")/.."
GEN=gen/android/app/src/main
[ -d "$GEN" ] || { echo "run 'tauri android init' in apps/mobile first"; exit 1; }
mkdir -p "$GEN/res/xml"
cp android/network_security_config.xml "$GEN/res/xml/network_security_config.xml"
MANIFEST="$GEN/AndroidManifest.xml"
grep -q networkSecurityConfig "$MANIFEST" || sed -i.bak 's|<application|<application android:networkSecurityConfig="@xml/network_security_config"|' "$MANIFEST"
rm -f "$MANIFEST.bak"
grep -q 'android:networkSecurityConfig' "$MANIFEST" || { echo "could not patch $MANIFEST"; exit 1; }
# the app needs the network and nothing else
grep -q 'android.permission.INTERNET' "$MANIFEST" || sed -i.bak 's|<application|<uses-permission android:name="android.permission.INTERNET" />\n    <application|' "$MANIFEST"
rm -f "$MANIFEST.bak"
echo "android project ready: LAN cleartext allowed, INTERNET permission present"

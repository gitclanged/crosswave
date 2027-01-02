#!/bin/bash
# Builds the unsigned app into dist/. Needs a Mac with Xcode. See docs/ios.md.
set -euo pipefail
cd "$(dirname "$0")/../.."
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml | head -1)
out=$PWD/target/ios
icon=apps/ios/Assets.xcassets/AppIcon.appiconset/icon.png
mkdir -p "$out" dist
cargo run --quiet --locked -p crosswave-ios --example icon -- "$out/icon.bmp"
sips --setProperty format png "$out/icon.bmp" --out "$icon" > /dev/null
xcodebuild -quiet -project apps/ios/Crosswave.xcodeproj -target Crosswave -configuration Release \
  -sdk "${1:-iphoneos}" SYMROOT="$out" OBJROOT="$out/obj" MARKETING_VERSION="$version" CODE_SIGNING_ALLOWED=NO
if [ "${1:-iphoneos}" = iphoneos ]; then
  ipa=$PWD/dist/crosswave-$version-ios-unsigned.ipa
  rm -rf "$out/Payload" "$ipa"
  mkdir "$out/Payload"
  cp -R "$out/Release-iphoneos/Crosswave.app" "$out/Payload/"
  (cd "$out" && zip -qry "$ipa" Payload)
  echo "Built $ipa"
fi

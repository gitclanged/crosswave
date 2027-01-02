#!/bin/bash
# Xcode runs this before it links the app. It builds the Rust part for the device or the simulator.
set -euo pipefail
cd "$(dirname "$0")/../.."
export PATH="$HOME/.cargo/bin:$PATH"
# Programs that run during the build are for the Mac, and Xcode's SDK is not.
unset SDKROOT
case "$PLATFORM_NAME" in
  iphoneos) target=aarch64-apple-ios ;;
  iphonesimulator) target=aarch64-apple-ios-sim ;;
  *) echo "error: Crosswave does not run on $PLATFORM_NAME"; exit 1 ;;
esac
# Messages in the app would otherwise name folders of this Mac, and with those the user's account.
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo"$'\x1f'"--remap-path-prefix=$PWD=crosswave"
# An error in Rust should become a message and not end the app.
export CARGO_PROFILE_RELEASE_PANIC=unwind
cargo build --release --locked -p crosswave-ios --target "$target"
cp "${CARGO_TARGET_DIR:-target}/$target/release/libcrosswave_ios.a" "$BUILT_PRODUCTS_DIR/"

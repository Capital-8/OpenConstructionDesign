#!/bin/bash
# SPDX-License-Identifier: AGPL-3.0-only

# Calls that compile for wasm32 but stop the editor in the page (process id, temp folder, sleep).
# ci.yml and branch-check.yml both run this from the root of the checkout they check.
export CC_wasm32_unknown_unknown=clang AR_wasm32_unknown_unknown=llvm-ar
export CLIPPY_CONF_DIR="$PWD/tools/web/wasm-lints"
cargo clippy --locked -p ddc-web-editor --target wasm32-unknown-unknown --color never --message-format=short -- -A clippy::all -W clippy::disallowed_methods 2>&1 \
  | python3 tools/web/wasm-lints/check.py

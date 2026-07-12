#!/usr/bin/env bash

set -euo pipefail

cargo fmt --all -- --check
cargo check --all-targets
cargo clippy --all-targets --all-features -- -D warnings

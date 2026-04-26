#!/bin/bash

cargo build --release
rm -rf exe 1>/dev/null 2>&1
mkdir exe
cp target/release/google_rss exe/google_rss
cargo clean
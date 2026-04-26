@echo off

cargo build --release
rmdir /s /q exe 1>NUL 2>&1
copy target/release/google_rss.exe exe/google_rss.exe
cargo clean

pause
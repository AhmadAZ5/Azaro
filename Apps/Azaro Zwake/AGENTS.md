# Azaro Zwake rules

1- every update to Zwake bumps the patch version in `Cargo.toml` (0.1.1 to 0.1.2, bigger changes bump the minor) and the same line in `Cargo.lock`
2- every update rewrites `NEWS` in `src/hq.rs` to one short line about what changed, that line is the what's new bar on the start screen and the welcome, and a new line shows once
3- the start screen and HQ header show the full version, so you can tell which build you are on

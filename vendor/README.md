# Vendored code

## winit

This is [winit](https://github.com/rust-windowing/winit) 0.30.13, the window library that Slint uses, with two changes for Windows.

1. On Windows 11, a window that moves to a monitor with another scale takes the position and size that Windows suggests.
   Without it, Win + Shift + Arrow leaves the window across two monitors, and a maximised window arrives shrunk.
   The change is [pull request 4341](https://github.com/rust-windowing/winit/pull/4341), which winit only has in its 0.31 series.
2. A mouse button takes its position from its own message.
   Without it, a press right after a movement counts at the place where the pointer was before, so a drag starts too early.
   Events of the 0.31 series carry this position themselves.

The changes are in `event_loop.rs` and `dark_mode.rs` under `winit/src/platform_impl/windows`, and their comments point here.
Examples, tests and documentation sources are left out.

Remove this folder, and the `[patch.crates-io]` section in the root `Cargo.toml`, when Slint uses winit 0.31 or later.

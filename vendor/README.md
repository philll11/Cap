# Vendored code

## winit

This is [winit](https://github.com/rust-windowing/winit) 0.30.13, the window library that Slint uses, with one change.

On Windows 11, a window that moves to a monitor with another scale takes the position and size that Windows suggests.
Without it, Win + Shift + Arrow leaves the window across two monitors, and a maximised window arrives shrunk.
The change is [pull request 4341](https://github.com/rust-windowing/winit/pull/4341), which winit only has in its 0.31 series.

Both changed places carry a comment that points here.
Examples, tests and documentation sources are left out.

Remove this folder, and the `[patch.crates-io]` section in the root `Cargo.toml`, when Slint uses winit 0.31 or later.

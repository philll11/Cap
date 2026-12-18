# Cap

A simple screenshot tool for Windows, with numbered badges to explain things step by step.

[![CI](https://github.com/philll11/Cap/actions/workflows/ci.yml/badge.svg)](https://github.com/philll11/Cap/actions/workflows/ci.yml)
[![Licence: MIT](https://img.shields.io/badge/licence-MIT-blue)](LICENSE)

![The editor, with numbered badges, an arrow, a speech bubble and a hidden card number on a screenshot](docs/editor.png)

Press Print Screen, drag an area, mark it up, and paste it where you need it.
There are no accounts, no uploads and no settings you have to look at first.

Cap is an independent project.
It is not related to Cap, the screen recorder from Cap Software, Inc. (cap.so).

## Install

Download the latest version from the [releases page](https://github.com/philll11/Cap/releases):

- `Cap-<version>-setup-x64.exe` installs Cap for your own account, without administrator rights.
- `Cap-<version>-portable-x64.zip` runs from any folder.

Both are the same program and keep their settings in the same place.
Cap needs a 64-bit version of Windows 11, or Windows 10 22H2.

### "Windows protected your PC"

The files are not signed, because a certificate costs more than a small free project can justify.
Windows therefore warns about every new version until enough people have used it.
To go on, choose **More info** and then **Run anyway**.

You can check a download first.
`SHA256SUMS.txt` on the releases page lists the checksum of every file, and the [GitHub CLI](https://cli.github.com) tells you whether a file was built from this repository:

```
gh attestation verify Cap-<version>-setup-x64.exe --repo philll11/Cap
```

Smart App Control, which is on in some installations of Windows 11, blocks unsigned programs without a way around it.

### Update or remove

To update, run the new setup program.
For the portable version, unpack the new one into a folder of its own and start it once by hand: it takes over from the old copy, also for the start at sign-in.
Your settings stay, and an old copy that is still open asks about unsaved marks before it makes way.

To remove Cap, uninstall it in the Windows settings.
For the portable version, switch off **Start when I sign in to Windows** and give Print Screen back to Windows in **Preferences**, choose **Quit** from the icon, and delete the folder.

## Capture

| Shortcut | Result |
|---|---|
| Print Screen | Freezes the screen, so you can choose what to capture |
| Alt + Print Screen | The focused window |
| Ctrl + Print Screen | The whole screen that the pointer is on |

On the frozen screen:

- **Drag** to capture an area.
- **Click** a window to capture it.
- Press **Enter** for the highlighted window, or **Print Screen** again for the whole screen.
- Press the **arrow keys** to move the pointer by one pixel, or hold **Space** while dragging to move the area.
- Press **Esc** or the right mouse button to cancel.

**Capture all screens** takes every monitor in one picture.
It has no shortcut until you choose one in **Preferences**.

The capture is on the clipboard straight away, and opens in the editor.
Preferences has a switch for each of the two, and one to save every capture to a folder.
That file shows the screen as it was captured, until you save from the editor.

## Edit

| Tool | Key | Tool | Key |
|---|---|---|---|
| Select | V | Text | T |
| Number | N | Speech bubble | S |
| Arrow | A | Highlight | H |
| Line | L | Obfuscate | O |
| Rectangle | R | Crop | C |
| Ellipse | E | Resize | Z |
| Pen | P | | |

**Ctrl + Enter** copies the result and closes the editor.
**Ctrl + C** copies it and keeps the editor open.
**Ctrl + S** saves it to your screenshots folder, and brings the copy on the clipboard up to date.

**Numbers** count by themselves: every click places the next one.
Select one and press **Delete** or click the bin, and the others close the gap.
Select one and type a number up to 999, and the later ones follow on from it.
Set **Next number** to 1 to start again.

**Obfuscate** replaces an area with blocks that only know its average colour.
Nothing of the original text is left to recover, unlike with ordinary blurring.
The capture is on the clipboard before you cover anything, so copy or save the result before you paste.
The clipboard history of Windows (**Windows key + V**), if you use it, keeps that first copy as well.

**Text** and **Speech bubble** end with **Enter**, and **Shift + Enter** starts a new line.

**Crop** and **Resize** change the copied and saved image, and cropped parts are not in it.

Cap asks before marks would get lost.
When Windows shuts down without waiting for an answer, Cap saves them to the screenshots folder.

## Change the shortcuts

Open **Preferences** from the icon next to the clock, and choose **Shortcuts**.
Windows may keep the icon behind the arrow there, and you can drag it out to keep it in view.
Starting Cap again opens Preferences too.

Click a field and press the new keys.
Cap tells you when another tool or another app already uses them.

### Print Screen opens the Snipping Tool

Windows 11 gives the key to its own Snipping Tool.
Cap notices this and offers to take over the key.
It never changes the Windows setting by itself, and **Preferences** can give the key back.
Uninstalling Cap gives it back as well.

### Print Screen does nothing

Another screenshot tool may hold the key, for example Greenshot or ShareX.
Close that program or change its shortcuts, or choose other keys for Cap.
An amber dot on the Cap icon means that a shortcut is not available.
Cap takes it within a few seconds after the other program lets go of it.

While the window of a program that runs as administrator has the focus, such as Task Manager, Windows keeps the key to itself.
**Alt + Print Screen** and **Ctrl + Print Screen** still work there, and so does a click on the Cap icon next to the clock.

### A screenshot cannot be saved

**Controlled folder access**, a protection against ransomware in Windows Security, can stop Cap from writing to Pictures.
Allow Cap there, or choose another folder in **Preferences**.

## Privacy

Cap never connects to the internet.

| What | Where |
|---|---|
| Settings | `%AppData%\Cap Screenshot\settings.toml` |
| Logs, for when something goes wrong | `%LocalAppData%\Cap Screenshot\logs` |

Logs contain no images and no text from your screen.
Uninstalling leaves both folders in place, so delete them by hand if you want to.

## Limits

- Colours of HDR screens are not exact.
- Windows that forbid screenshots, such as some password managers and video players, are black or missing in the picture.
- There is no scrolling capture, video, text recognition or delayed capture.

## Build it yourself

You need [Rust](https://rustup.rs) and the C++ build tools of Visual Studio.

```
cargo run -p cap
cargo test --workspace
```

| Folder | Contents |
|---|---|
| `crates/cap-core` | Marks, numbering, undo, geometry, shortcuts and settings, without any Windows code |
| `crates/cap` | The program: capture, overlay, editor and Preferences |
| `vendor` | A copy of one dependency with three fixes, explained in [its own README](vendor/README.md) |

The tests in `crates/cap/tests/desktop` start the real program and use the keyboard, the mouse and the clipboard of the computer they run on.
`cargo test` leaves them out, and GitHub runs them for every pull request.
To run them yourself, use a computer that you do not need meanwhile:

```
cargo test --package cap --test desktop -- --ignored
```

`scripts/package.ps1` builds the installer and the portable version, and needs [cargo-about](https://github.com/EmbarkStudios/cargo-about).
A tag such as `v1.0.0` makes GitHub build a draft release, with the notes of that version from [CHANGELOG.md](CHANGELOG.md).

## Licence

Cap is free software under the [MIT licence](LICENSE).
Every release contains the licences of the work of others inside it.

[![Made with Slint](docs/made-with-slint.png)](https://slint.dev)

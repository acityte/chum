# Chum

Chum is a small Windows game played on top of the desktop. Every open program is a pixel fish, sized by the memory it uses. The player is the shark, and eating a fish closes its program.

![A shark swims over a desktop with three windows. It eats a small fish, then a whale much bigger than itself, and spits out the bones](docs/demo.gif)

The recording shows practice mode, which uses made-up programs.

## Features

- Six kinds of fish, from a minnow (under 100 MB) to a whale (2 GB and more)
- Practice mode, which closes nothing and is on at the first start
- An ocean that floods the desktop, for a scene without the windows behind it
- A polite close first: programs can ask to save, and nothing is forced without a warning
- A list of programs that can never be eaten, such as Windows, antivirus and anti-cheat software
- One file, with no installer, no account and no internet connection

## Installation

Download `Chum.exe` from the [latest release](https://github.com/acityte/chum/releases/latest) and run it. Administrator rights are not required. To remove Chum, quit it and delete the file and the folder `%LOCALAPPDATA%\Chum`.

**Requirements:** 64-bit Windows and a graphics card. Chum is developed and tested on Windows 11. Windows 10 has not been tested.

**Security warning:** the file is not signed, so Windows may display "Windows protected your PC". Select **More info**, then **Run anyway**. Smart App Control may block Chum entirely if it is turned on. Antivirus software may also be suspicious of a program that closes other programs. The SHA-256 hash of the file is listed with each release.

## Usage

Move the mouse to swim and click a fish to bite it. Chum plays on the screen that has the mouse when it opens.

| Key | Action |
| --- | --- |
| Left click | Bite |
| `P` | Switch between practice and real programs |
| `O` | Ocean on or off |
| `M` | Sound on or off |
| `Esc` | Hide Chum |
| `Ctrl+Shift+F9` | Show or hide Chum |
| `Q` | Quit |

Chum stays open when another screen, the taskbar or the Start menu is used, and waits until it is clicked again. It hides when a program on its own screen comes to the front. The icon by the clock shows, hides and quits Chum.

## What a bite does

**The first bite asks.** It has the same effect as the X of a window, so a program can still offer to save. If it opens a question in a new window, that window comes to the front and the fish swims free.

**A program that closes** right after the bite leaves a bone, and its memory is added to the score. The score is an estimate: Windows rarely frees exactly the amount a program used.

**A program that stays open,** or continues to run without a window, is spat out again with a red warning. Biting it a second time within 12 seconds ends it by force. **Work that is not saved is then lost.** After 12 seconds, or after Chum was hidden, a bite is polite again.

Some programs ask to save inside their own window, as Notepad does. Chum cannot detect this, so the warning mentions that the program may be asking.

These programs cannot be eaten:

- Windows itself and everything in the Windows folder
- Known antivirus, firewall and anti-cheat software, and all processes protected by Windows
- Programs that run as administrator

The list of security software is based on names and cannot be complete. File Explorer and programs without a window do not appear at all.

## Performance

Measured on a laptop with an RTX 4070 and a 2560 x 1440 screen at 260 Hz.

| | Open | Hidden |
| --- | --- | --- |
| Memory | about 70 MB | about 25 MB |
| Processor | about 13% of one core | none |

## Privacy

Chum reads the names, windows and memory use of open programs to draw the fish. Nothing leaves the PC. Only the mode, the sound setting and the ocean setting are saved, in `%LOCALAPPDATA%\Chum\settings.txt`.

## Building from source

Chum is written in Rust and needs the MSVC toolchain and the Windows SDK.

```
cargo run --release
```

`pwsh -File check.ps1` runs the formatter, the linter and the tests. The tests close only dummy programs that they start themselves. `pwsh -File release.ps1` builds the file for a release.

The closing of programs is limited to one file, [src/bite.rs](src/bite.rs).

## License

[MIT](LICENSE)

<h1 align="center">SmoothRust</h1>
<p align="center">A calm, fast desktop for Windows 11 that can take the place of Windows Explorer altogether.<br>
<a href="https://github.com/laroping/smooth-desktop">Smooth Desktop</a>, with many more of the tools of <a href="https://github.com/HuhDept/WinRust">WinRust</a> in the same look.</p>
<p align="center">
  <img src="https://img.shields.io/badge/Windows%2011-x64-5aa8ff" alt="Windows 11, x64">
  <img src="https://img.shields.io/badge/written%20in-Rust-f07a5a" alt="Written in Rust">
  <a href="../LICENSE"><img src="https://img.shields.io/badge/licence-GPL--3.0-35d6b4" alt="GPL 3.0"></a>
</p>
<p align="center"><a href="#what-it-adds">What it adds</a> · <a href="#smoothrust-shell">SmoothRust Shell</a> · <a href="#building-it">Building it</a> · <a href="#good-to-know">Good to know</a> · <a href="#credits">Credits</a></p>

![Quick settings, the home panel and Start above the bar](../docs/images/dark.webp)
<sub>A picture from Smooth Desktop, whose look SmoothRust keeps.</sub>

SmoothRust is a personal version of Smooth Desktop. The floating glass bar, Start, the quick search, the file explorer and the task manager come from there, and
[its own page](../README.md) describes them. This page is about what is different here.

The program is called *SmoothRust* too, and its file is `SmoothRust.exe`. Its settings stay in `%LOCALAPPDATA%\Smooth Desktop`, where Smooth Desktop keeps them as well.

## What it adds

### Apps

| | |
|---|---|
| **PC Settings** | display, sound, power, network, Bluetooth, apps, updates, wallpapers and more, with one search over all of them |
| **Clean-up** and **Debloat** | pages of PC Settings: what can go from the drive, and a switch for each thing Windows does that nobody asked for |
| **Photo viewer**, **Notepad**, **Calculator**, **Player** | for pictures, plain texts in tabs, sums with a history, and films and music with subtitles |
| **Disk space** | a map of what fills a drive |
| **Registry**, **events**, **devices**, **disks** | system tools that leave out or refuse the most dangerous steps. The disk manager erases nothing |

### On the bar and the desktop

- **Snipping tool.** <kbd>Win</kbd>+<kbd>Shift</kbd>+<kbd>S</kbd> takes a picture or a recording of an area, a window or the full screen.
- **Screen recorder.** <kbd>Win</kbd>+<kbd>Shift</kbd>+<kbd>R</kbd> records at 30 or 60 frames per second, with the sound of the computer and the microphone if you want.
- **Shortcuts of your own** that open apps, folders and files.
- **Search everywhere.** Any file on all drives, and `text:` for words inside files. The index of all drives is off until you turn it on.
- **Notifications in the pill only,** if you like that better than the pop-ups of Windows.
- **Desktop icons that behave.** They are named right where they are, show their whole name when selected, and keep it while they are dragged.

### For laptops

- A light that shows whether the NVIDIA card is awake, without waking it, and which apps use it.
- The refresh rate in Quick settings. It can follow the charger.
- Chosen apps close on battery and open again on the charger.
- Minimized apps can be kept quiet.

## SmoothRust Shell

Normally SmoothRust runs on top of Windows Explorer, and everything is as before once you quit. With *Settings → General → SmoothRust Shell* it becomes the shell of
Windows instead: from the next sign-in on, Explorer is not started at all. It comes from Smooth Desktop, where it is called *Permanent mode*. SmoothRust adds more ways back.

**If anything goes wrong, one of these brings Explorer back:**

| | |
|---|---|
| <kbd>Ctrl</kbd>+<kbd>Alt</kbd>+<kbd>Shift</kbd>+<kbd>E</kbd> | at any time, also when the bar is frozen |
| Settings | the same switch, then sign out |
| Task Manager | *Bring Windows Explorer back* in its "…" menu |
| Left <kbd>Shift</kbd>+<kbd>Ctrl</kbd> | held while signing in |
| Safe Mode | starts Explorer by itself |
| `C:\Program Files\Smooth\rollback.bat` | from any command prompt |

The first start is a trial: it asks whether to keep the mode, and without an answer the next start goes back to Explorer. A bar or desktop that crashes or freezes is started
again, and if the bar keeps crashing, Explorer comes back.

Virtual desktops and <kbd>Win</kbd>+<kbd>Tab</kbd> belong to Explorer and are missing in this mode.

> [!WARNING]
> SmoothRust Shell replaces a central part of Windows and is still young. Save your work and try a way back before you rely on it.

## Building it

There is no download yet. Get [Rust](https://rustup.rs) and the Visual Studio C++ build tools, then:

```
git clone https://github.com/r1verie/SmoothRust
cd SmoothRust
cargo build --release -p smooth-shell
```

The program is `target\release\SmoothRust.exe`, one file with nothing beside it. Put it in a folder of its own and start it.

## Good to know

- It is made for and tried on one laptop, a Razer Blade 16 with Windows 11. Other computers may bring surprises.
- It tells you about new releases of Smooth Desktop but does not install them, because they would replace what is added here.
- The program is not signed, so Windows may warn before the first start.
- Please do not report problems with this version to the projects it comes from. They did not make these changes.

## Credits

Nearly everything here stands on the work of others:

- [**Smooth Desktop**](https://github.com/laroping/smooth-desktop) by laroping: the program itself, its look and Permanent mode.
- [**Smooth**](https://github.com/fursonek/smooth) by fursonek and its contributors, which Smooth Desktop grew out of.
- [**WinRust**](https://github.com/HuhDept/WinRust), © 2026 Lemxy: the explorer, the task manager and nearly all of the apps above, changed to fit in
  ([licences](../licenses/winrust)).

If you like it, give them a star first.

Free software under the [GNU GPL, version 3](../LICENSE); the parts from WinRust are under MIT or Apache-2.0. An independent project, not affiliated with or endorsed by
Smooth Desktop, Smooth, WinRust or Microsoft. Windows is a trademark of Microsoft.

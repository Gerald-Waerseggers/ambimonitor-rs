# ambimonitor-rs

Drives the LED strip around this PC's monitor, without SyncLight. The strip follows the colours of
the screen, shows a steady colour, or plays its own effects, also to music. A settings window has
all of that with a preview. The program that drives the strip has no window, only an icon next to
the clock.

![The settings window](docs/settings.png)

It does what SyncLight does with this strip, but without the flicker when something moves across the
edge of the screen: each LED only follows what is next to it, and fades to its new colour. How
SyncLight does it, and how that was found out, is in [docs/SYNCLIGHT.md](docs/SYNCLIGHT.md).

| | This program | SyncLight 2.15.1 |
| --- | --- | --- |
| Processor, with a steady colour | nothing | 0.02% of a core |
| Processor, following a 4K screen | 0.6% of a core | Not measured. Copying the screen in the same way, 18 times a second, takes 36% of a core |
| Memory (working set) | 13 MB, and 30 to 40 MB while it follows the screen | 368 MB, with a steady colour |
| On the disk | 8 MB | 258 MB |

## Use

Build it with Rust. If you have rustup, `rust-toolchain.toml` gets the rest:

```powershell
cargo build --release
```

This builds two programs in `target\release`: `ambimonitor-rs.exe`, which drives the strip, and
`ambimonitor-rs-settings.exe`, the settings window.

Quit SyncLight with its icon next to the clock first: otherwise both keep changing the strip. Then:

```powershell
pwsh -File scripts\autostart.ps1
```

This copies both programs to `%LOCALAPPDATA%\Programs\ambimonitor-rs` and starts the lights, now and
each time you sign in. It adds **Ambimonitor Settings** to the Start menu, and SyncLight does not
start by itself any more. None of this needs administrator rights. Run it again after rebuilding.
`-Uninstall` undoes it all, except for your settings.

To try the program without installing it, start `target\release\ambimonitor-rs.exe`. It runs in the
background until you quit it with its icon, or with `ambimonitor-rs.exe --stop`.

The strip goes dark when the program stops, when the PC sleeps and when it shuts down, and lights up
again when the PC wakes up. `ambimonitor-rs.log`, next to the program, says what it found and what
went wrong. A strip that was unplugged is looked for again every few seconds.

## Settings

A click on the icon next to the clock opens the settings window. A right click has a menu to switch
the strip on and off and to change the mode.

| Mode | What the strip shows | What can be set |
| --- | --- | --- |
| Color | One steady colour | The colour |
| Screen sync | The colours at the edges of the screen, or in its middle | See below |
| Dynamic | One of its seven moving effects | How fast it moves |
| Rhythm | One of its seven effects that move to sound | Whether it listens with its own microphone or to what the PC plays, and how well the microphone hears |

What you change shows on the strip at once, unless you untick *Try changes on the strip*. **Apply**
(Ctrl+S) saves it. If you close the window without that, the strip goes back to what was saved.

Some settings have other names than in SyncLight:

| Here | SyncLight |
| --- | --- |
| Best for: Movie or Game | Movie mode, Game mode |
| Speed | Synchronization speed |
| Colors: Vivid or Soft | Synchronization color |
| Taken from: The edges or The center | Sync area |
| Stronger colors | Synchronization saturation |
| Pause while the mouse moves | FPS optimization in games. That is hardly ever useful here, because following the screen takes so little |
| Starts at the: Bottom left or Bottom right | Install: From left to right, From right to left |
| Limit the power | USB Power Optimization |

*Movie* fades from colour to colour, and *Speed* says how fast. At *Extremely fast* an LED is
halfway after 0.3 seconds, and at *Slow* after 0.8 seconds. *Game* shows every change at once.

SyncLight does not have *Only in full screen*. With it the strip follows the screen while a film, a
game or anything else fills the whole monitor, and otherwise has the colour that you chose for
*Color*. It takes 0.8 seconds to fade from one to the other. A maximized window does not count,
because the taskbar is still there. Neither does something in full screen behind another window.

**Setup** also has something that SyncLight does not: how many LEDs are on each side. This strip is
made for ultrawide monitors of 34 inches, with 15 LEDs on each side and 41 along the top. On a
monitor of 32 inches and 16:9, about 18 on each side should fit better. Tick *Show the sides in
three colors* and change the number until the colours meet at the corners.

The settings are in `%APPDATA%\ambimonitor-rs\settings.toml`. The strip follows that file, so you
can also change it by hand: numbers that are too high or too low are brought into range, and a file
with a mistake is ignored, with a line in the log. `--settings FILE` makes either program use
another file.

## Changing it

| What | Where |
| --- | --- |
| How the screen becomes colours | `src/ambient.rs` and `src/color.rs` |
| What is sent when | `src/lights.rs` |
| The messages | `src/protocol.rs` |
| The settings window | `src/bin/ambimonitor-rs-settings` |

`cargo test` compares the colours of pictures that stand still with a recording of SyncLight's own
code, byte by byte. It also checks that LEDs do not jump when something moves, and what is sent in
all situations. It never touches the real strip. If the lights are driven from `target\release`,
stop the program before you build again: Windows does not let a running program be replaced.

**Take care with new messages.** Two of SyncLight's commands, `81` and `95`, write another model
number and another number of LEDs into the strip. After that neither program may recognise it any
more. They are left out of `src/protocol.rs` on purpose.

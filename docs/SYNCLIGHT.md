# How SyncLight drives the strip

This describes SyncLight 2.15.1 by Robobloq and the LED strip on this PC, which has firmware 1.8.2, as found on 22
December 2026. [The last section](#how-this-was-found-out) says how, and what could not be checked.

SyncLight is an Electron program. It copies the screen many times a second, divides the picture into fields, gives each
LED the colour of the field next to it, and sends the colours over USB:

```
screen  -->  192 x 108 pixels  -->  16 x 9 fields  -->  colours of 71 LEDs  -->  message  -->  strip
```

The effects of "Dynamic" and "Rhythm" are different: the strip plays them by itself, and SyncLight only says which.

## The strip

USB `1A86:FE07`, made for monitors of 34 inches. SyncLight calls it a "backlight strip for monitor" with the model
number `000501`. The same model comes with 54, 65 and 77 LEDs for monitors of 24, 27 and 32 inches.

Windows sees two devices:

* Interface 0 takes and sends HID reports of 64 bytes (usage page `FF00`, usage 1). Everything below goes through it.
* Interface 1 is a keyboard. It types the address of its maker's website when the strip gets power, unless it was told
  not to with `93`. SyncLight does that each time it connects.

## Messages

Numbers are hexadecimal here. A message is cut into pieces of 64 bytes, and the last piece is filled up with zeros.

| | Bytes |
| --- | --- |
| Most messages | `52 42`, length, number, command, content, checksum |
| Colours that follow the screen | `53 43`, length in two bytes with the high one first, number, `80`, content, checksum |

The length counts the whole message. The number goes from 1 to 254 and starts over. The checksum is the sum of all bytes
before it. Colours come in sections of five bytes: the first LED, red, green, blue and the last LED. The first LED of
the strip has the number 1.

| Command | Content | Meaning |
| --- | --- | --- |
| `80` | Sections | Colours that follow the screen |
| `82` | | Describe yourself |
| `83` | | Tell your serial number |
| `85` | `02`, 0 to 6 | One of the seven "Dynamic" effects |
| `85` | `03`, 0 to 6 | One of the seven "Rhythm" effects, with the sound at the strip's own microphone |
| `86` | Sections | Colours that stay. SyncLight adds a black section from after the last LED to 254 |
| `87` | 5 to 255 | Brightness. Colours that stay only change with it when they are sent again |
| `8A` | 0 to 100 | How slow the "Dynamic" effects are: 100 minus what SyncLight shows |
| `8B` | 0 to 100 | How well the microphone hears |
| `93` | `00` | Do not type the address |
| `97` | | Off (since firmware 1.8.0) |
| `98` | 0 to 6, 0 to 100 | A "Rhythm" effect, and how loud it is on the PC (since firmware 1.8.2) |

SyncLight also has `89` (switch off after some time), `91` (external audio) and `96` (white light), but does not offer
them for this strip.

**`81` and `95` write another model number and another number of LEDs into the strip.** SyncLight has them too, but
nothing that this strip can do needs them. They were never tried, and this program does not have them at all, so that no
mistake can send them.

The strip answers with a message of the first kind, with the same number and command. `80`, `86` and `98` get no answer.
The answer to `82` has the model number in bytes 5 to 7, the size of the monitor in inches in byte 8, the number of LEDs
in byte 11, the serial number in bytes 12 to 19 and the firmware version in bytes 21 to 23.

When somebody presses the button on the strip's cable, the strip sends `F1` by itself. If byte 6 is 1, SyncLight starts
to follow the screen. If it is 0, SyncLight stops that and leaves the strip alone. In both cases it sends nothing for
half a second.

## How fast the strip is

The strip keeps the messages that it gets and works through them one report after the other. How long it takes for one
depends on what it is doing. This was measured with the question `82`:

| What it does | Time for a report |
| --- | --- |
| Steady colour, colours that follow the screen | 1 ms |
| Dynamic 1 and 2 | 6 and 16 ms |
| Dynamic 3 to 7 | 95 to 107 ms |
| Rhythm 1 to 6, and 7 | 41 ms, and 55 ms |
| Rhythm with the sound of the PC (`98`) | 45 ms, and 51 ms for the last effect |
| Off | 220 ms |

* While it is off, it takes a second to tell the strip four things. But as soon as it shows a colour it is quick again,
  so this program first sends black. Then the strip is lit after 0.3 seconds.
* SyncLight measures the sound every 40 ms and sends each result. When messages really come that fast, they pile up in
  the strip, and after three seconds the lights are a third of a second behind the music. This program measures every 20
  ms and sends the loudest of the last 60 ms.
* In Dynamic 1 the strip misses most of what comes right after something else. That is why this program repeats what the
  strip does not answer, and sends the first colours of the screen every 50 ms for half a second.
* When no more colours of the screen come, the strip keeps the last ones, for 14 seconds at least.

## Following the screen

1. The screen is copied every 20, 30, 40 or 120 ms ("Synchronization speed"), and the time for the copy comes on top. Of
   every 20 x 20 pixels, one is taken.
2. The picture is divided into fields, depending on its shape: 16 x 9 for 16:9, 21:9 and 32:9, 8 x 5 for 16:10 and 3:2,
   4 x 3 for 4:3, 10 x 8 for 5:4, and 6 x 4 for all others. Strips with few LEDs get 6 x 5 or 3 x 2. If the "Sync area"
   is the centre of the screen, only the middle 60% of the width and the height are divided.
3. "Vivid" takes the pixel in the middle of a field, and "Soft" the average of all its pixels.
4. "Movie" takes the average of the last ten pictures. Then it looks for black bars: if as many rows of fields are
   completely black at the top as at the bottom, or columns at the left and the right, the fields next to them are
   spread over them. "Game" does neither.
5. If all of the top row is nearly black (at most 9 of 255), the LEDs along the top get the second row.
6. The LEDs go up the left side, along the top and down the right side, or the other way round. How many there are on
   each depends on the size of the kit. This one has 15, 41 and 15. LEDs that are left over when a side is shared among
   its fields go to the fields at both ends in turn.
7. Each colour is cleaned: nearly black becomes black (at most 20), and a colour with one strong channel (at least 200)
   and two weak ones (at most 50) becomes pure red, green or blue.
8. "Synchronization saturation" makes the saturation three times as high, in HSL.
9. "USB Power Optimization" makes a colour darker until its three channels add up to 255 at most, so that white is no
   brighter than red.

"FPS optimization in games" checks every 100 ms whether the mouse moved, and sends no colours while it does.

When SyncLight quits or Windows shuts down it switches the strip off. Before the PC sleeps it sends black, and after
that the last colour or effect again.

## What this program does differently

* It has Windows shrink the picture on the graphics card and only fetches 240 x 135 pixels of it. So a pixel is the
  average of 16 x 16 pixels on the screen, where SyncLight takes a single one. When the screen stands still, there is
  nothing to do.
* Copying a 4K screen in SyncLight's way takes 34 ms on this PC, and so its pictures are 54 ms apart at the highest
  speed. Here they are 20 ms apart.
* SyncLight makes LEDs flicker when something crosses the edge of the screen, because steps 4 and 5 decide for all LEDs
  at once. If anything gets into a dark top row, all LEDs along the top show that row instead of the second one, and
  most of them go black. If anything gets into a black bar, all LEDs next to the bars go black. Here each LED only goes
  by the fields next to it: as far as they are black, it shows what is behind them. Bars count once they have been there
  for a second. Something in them does not end that, unless it covers a third of a line in both of them for a second.
* In "Movie", each LED fades to its new colour. It starts and arrives gently, and is halfway at the same time as with
  SyncLight: after 0.27 seconds at the highest speed, and after 0.77 at the lowest. The colours go out every 20 ms at
  all speeds. SyncLight looks for bars and does steps 5 to 9 after it took the average, so its LEDs jump where these do.
* Step 7 is gradual. SyncLight lets an LED jump from black to 21 of 255, and from 200 to 255 when a colour becomes pure.
  Here colours up to 24 are darkened in part, and those with one channel from 191 and two up to 59 become pure in part.
* SyncLight limits the power with the colours from before it raises the saturation. With both options on, bright colours
  lose the added saturation again. Here the limit comes last.
* How many LEDs are on each side can be changed.
* In HDR, the colours are converted to what they would be on an ordinary screen.
* Colours are only sent when they change, and once a second.
* Quitting and sleep can leave the strip as it is.

These things of SyncLight are missing, because they have nothing to do with this strip: its other LED products,
keyboards and mice, Bluetooth and the radio dongle, groups of devices, languages, the update check, feedback, crash
reports, and a switch for the transparency of Windows 10's taskbar.

## How this was found out

* SyncLight's `app.asar` was unpacked and read with [REA](https://github.com/morluto/rea), without running it. Almost
  all of the above is in its `.webpack\main\index.js`. Its `quiklight.node` copies the screen and measures the sound.
* SyncLight's own code for following the screen was then run in Node.js, on its own and without access to the PC or the
  strip, with made-up pictures. `tests/synclight.txt` has the 73 messages that it wanted to send in 46 cases, each for a
  picture that stands still, and this program sends the same bytes.
* The messages were tried on the strip, and its answers and their timing were measured from the PC.

| File | SHA-256 |
| --- | --- |
| `SyncLight.exe` | `804e882763b0a96cf35e5581d3814cba103cc0b1310d495c29698ee135c6bc76` |
| `resources\app.asar` | `397d5194c05ec453456e0cf7d5604823ff556a971020923c3d71c5b72a398523` |
| `quiklight.node` | `169cef7996649a6481bb93cc41db02b8574b0ce4b3a1f4b74549c9ccc0211e37` |

What could not be checked:

* What the LEDs look like next to SyncLight. The messages are the same for a picture that stands still, but the pictures
  are not taken in the same way.
* The button on the cable, and that the strip types an address. Both were read from SyncLight's code.
* HDR and screens on their side. Only tests with made-up pictures cover them.
* The time that SyncLight itself needs for a picture. The 34 ms were measured with a small program that copies the
  screen with the same calls.
* The strip answers the brightness 255 with 229 (`E5`). Whether it means a limit is not known.

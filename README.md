# Computer use

<picture>
  <source media="(prefers-reduced-motion: reduce)" srcset="docs/not-a-robot-still.png">
  <img src="docs/not-a-robot.webp" alt="On a Windows desktop, Mario types a birthday card in the front window. In Notepad behind it, his agent writes letter by letter: Dear Mario, I can't tick 'I am not a robot'. I would rather not lie. Your robot. Calculator, also behind, works out 6 times 7 by itself. Mario's window stays in front.">
</picture>

*Filmed on Windows 11 at real speed. The words are scripted; the letters in Notepad and the presses in Calculator are made by this plugin's driver.*

An experiment: it works for its author, may break with any update of macOS, Windows or Hyprland, and lives on GitHub only. The
Windows half is younger than the Mac's and was tried on one virtual PC; the Linux one is the youngest.

Two things for a Mac, a Windows PC or a PC with Omarchy that is one of your Pi's machines ([more on Windows](#windows), [more
on Linux](#linux)):

- **Agents work with its apps in the background.** They read a window, press its buttons, type into its fields and take
  pictures of it. The pointer stays where it is, nothing comes to the front, and you go on working in your own app.
- **Remote desktop: you see and control its screen from your Pi**, in a browser on a desktop or a phone, as sharp video.

<img src="docs/1-screen.png" width="720" alt="A session in Pi with a computer's screen beside the chat, in a tab named after the computer">

## Before you install it

**Both follow the rules of Pi's terminals.** Whoever has a shell on a computer already has this power there, so there is no
right of its own to give:

- **Everyone who may use a computer in a session can see and control its whole screen there.** Whoever may only read the
  session sees it while one of them has it open.
- **Every agent has the tools from the start**, on the computers it may work on. They are a set like Pi's other agent tools:
  in Settings, **Agent tools**, **Computer use tools** has a switch for each, for all of your Pi or overridden in one place.

What that means on a computer where someone is signed in:

- **An agent with these tools can do there whatever that user can**, in every app and with everything they are signed in to.
  **That includes your Pi:** where you are signed in to it in a browser there, the agent can press Share, approve a request or
  change a setting, as you.
- **Whoever can write to such an agent has the same power.** Sharing the place shares it.
- **What is on a screen is untrusted.** A web page or a mail can hold text written for the agent. The tools tell it not to
  follow any; that is advice, not a wall. Give it what the task needs.
- **Someone who controls the screen sits at that computer**, with its mouse and keyboard.
- A screenshot stays in the conversation, for everyone who may read it.

## Install

```sh
pi-roam plugin install git:github.com/badlogic/pi-roam-computer-use
```

or **Add plugin** on the Plugins page with `git:github.com/badlogic/pi-roam-computer-use`. It needs Pi Roam 1.11 or newer.
Nothing is installed on the computer by hand: it has to be a machine of your Pi (This device, a Radius machine or an SSH host).
At the first use the Pi's server downloads the driver from this repository, checks it, and puts it there. **Not on Linux
yet: [build the driver](#on-linux-build-the-driver-first) there before you install.**

Inside it is still called `badlogic.mac-cu`, as it began on the Mac alone: that is the name in the list of plugins and in
the tools.

Then:

- **Agents** have the tools. Ask one to do something in an app of the computer it works on, or name the computer.
- **You** open a session, press **+** and then **Remote desktop**, and pick a computer. With one computer it opens at once.

**More than one remote desktop at a time needs a Pi Roam newer than 1.12.** Up to that version **+** leads to the same tab
each time.

### On Linux, build the driver first

The driver is the small program that reads and operates the apps on the computer. For macOS and Windows it is built on GitHub
and downloaded from there. **For Linux there is no download yet**: installed as above, the plugin says "This version of the
plugin has no released driver" there. Until there is one you build it yourself. That takes a few minutes, most of it
downloads, and up to 2 GB for the Rust compiler. The plugin then runs from the folder you built it in.

An agent can do it for you. Give this to one that has a shell on the PC your Pi runs on:

```text
Build and install the Linux version of the Pi Roam plugin "Computer use" on this PC. Go through these steps in order. If one
fails, stop and tell me what it said. Don't work around it.

1. Check that this PC fits. Change nothing yet.
   - `uname -m` says x86_64, and `omarchy version` says 4 or newer.
   - `pi-roam --version` says 1.11 or newer, and `pi-roam status` says it is running. If it is older, stop and tell me:
     updating Pi Roam restarts it, and an agent that runs in it stops with it.
   - `df -h ~` shows at least 3 GB free.

2. Check the tools: `c++ --version`, `nasm --version`, `mise --version` and `node --version`. If c++ or nasm is missing, ask
   me to run this myself, since it needs my password, and wait until I have:
     sudo pacman -S --needed base-devel nasm

3. Get the source. The folder has to stay afterwards, because the plugin runs from it. If it exists already, ask me first.
     git clone --branch linux-omarchy https://github.com/joe5saia/pi-roam-computer-use.git ~/Projects/pi-roam-computer-use
     cd ~/Projects/pi-roam-computer-use

4. Build the driver. mise brings the right Rust compiler; a plain `cargo` may be another version or none.
     mise x rust@1.98.1 -- scripts/build-driver-linux.sh
   At the end it prints the SHA-256 of driver-linux/bin/computer-use-driver-linux.

5. Have this PC's Pi use that driver:
     node scripts/use-driver-linux.mjs
   It copies the driver into the Pi's data folder and writes its SHA-256 into driver.json. Leave that change there and don't
   commit it: without it the plugin doesn't find the driver.

6. Before you install, tell me this and wait for my yes: "Once it is installed, every agent on this Pi can read and operate
   the apps on this PC, with everything you are signed in to. You can switch that off in Settings, Agent tools, Computer use
   tools." Then:
     pi-roam plugin install --yes ~/Projects/pi-roam-computer-use

7. Check it. `pi-roam plugin list` shows badlogic.mac-cu as on. If you have the tools badlogic__mac_cu__tools, call `status`
   (it should say system linux and locked false) and `apps`, and nothing that presses or types. If you don't have them, tell
   me to ask an agent in a new Pi session which apps are open on this PC.

8. Tell me what you did, and that:
   - the folder ~/Projects/pi-roam-computer-use has to stay;
   - browsers and Electron apps that are open now have to be restarted once before agents can read them;
   - nothing works while the screen is locked.
   Then offer to delete driver-linux/target, about 260 MB that only the build needed.
```

To update it later, in that folder:

```sh
git checkout driver.json && git pull
mise x rust@1.98.1 -- scripts/build-driver-linux.sh && node scripts/use-driver-linux.mjs
pi-roam apply
```

## Permissions on the Mac

macOS asks once, and only someone at that Mac can say yes, in **System Settings > Privacy & Security**:

| Permission | For |
| --- | --- |
| Accessibility | reading and operating apps, controlling the screen |
| Screen & System Audio Recording | pictures of windows, seeing the screen |

They belong to the program that runs commands there for your Pi, not to this plugin: **pi-env** for a Radius machine
or an SSH host, the app or terminal Pi was started from for This device. The computer use tools' Settings list your machines: press
**Check** to see what is missing, **Ask on that computer** to bring up macOS's own prompt and the right page there. The row
changes by itself once it is granted. The screen shows the same row when something is missing.

Updating the driver changes nothing about the permissions. Updating pi-env may: it carries no signature that macOS could
recognize it by, so expect macOS to ask again.

## The agents' tools

Behind code mode, `badlogic__mac_cu__tools__<verb>`, on the machine the conversation works on or the one named by `machine`:

| Tool | Does |
| --- | --- |
| `status` | which permissions are missing, whether the screen is locked |
| `apps` | the running apps and their windows |
| `tree` | what a window shows: role, label, value, place and states of its elements |
| `screenshot` | a picture of one window, also while others cover it; never the whole screen |
| `press` | presses an element, a menu bar item (`menu: "File > Save"`), or takes an item of the menu it opens (`choose`) |
| `type` | types into a field, or replaces its text |
| `key` | a key with modifiers; a shortcut with cmd presses its menu item |
| `click` | a click at a point, for what has no element |
| `scroll`, `close_menu` | |

```js
const mac = tools.badlogic.mac_cu.tools;
const { elements } = await mac.tree({ app: "Notes", role: "TextArea" });
const done = await mac.type({ app: "Notes", role: "TextArea", text: "Call the dentist", see: "screenshot" });
image(done.screenshot);
```

Elements are named by what a person reads on them; no tree is needed first. Several that fit are answered as candidates.
Every action says who was in front, who had the keyboard, where the pointer was and the order of the windows, before and
after, and fails if it changed them.

## How it stays in the background

It asks the app itself, through macOS's accessibility interface: press this button, set this field. Keys and scrolling go to
that one app's process. What can't be done quietly is refused until the agent says `mayDisturb: true`:

- **A click** can bring the app's window above yours.
- **A native menu or select** takes your keyboard while it is open. It is opened in a pause of your typing, its item is
  taken at once, and it is closed: about 0.4 seconds, 0.05 when only its items are read. One that opens unasked is closed
  again. Menus a web page draws itself leave the keyboard alone, and menu bar items are pressed without opening the menu.

An app you have in front is left alone. An action asks again before every key and every press: bring its app to the front,
lock the screen or stop the agent, and it stops where it is. Something that needs a pause in your typing and gets none is
refused.

## Remote desktop

Each computer you open is a tab of the session, with its name; two can stand side by side. Click or tap into the picture and
you work it: the pointer moves for real, and what you type goes to whatever is in front there. Click elsewhere in Pi, change
the window or leave the page, and it is given back; whatever you held down is let go. A mouse that only passes over the
picture does nothing.

- Text arrives as you write it, umlauts and emoji too, pasted text as well: up to 20,000 bytes at once. A shortcut goes by its
  letter, on the computer's own keyboard layout. Shortcuts your browser keeps for itself (cmd+W, cmd+T) don't get there.
- The round button over the picture has the rest: who else is there, another display, filling the height, how fast it comes,
  and closing it for everyone in the session.
- **Several people at once**: whoever may use the computer does, and sees where the others point, with their names. A drag, a
  held key and typing are one person's until they are done; what another does meanwhile waits for a second, then it is left
  out and the page says so. Everyone who has this computer's screen open is together, also from another session. Who may only
  read hears of the people in their own session alone.
- **Whoever is at the computer has the last word.** While they use its mouse or keyboard, and for a second after, nothing from
  afar counts. On a Mac, macOS shows its own sign all the while: stop the sharing in it, and the picture comes back only once
  someone who may use the computer asks for it. A locked screen is neither shown nor controlled. What the driver sees of
  their mouse and keys, and that it keeps none of it, is in [SECURITY.md](SECURITY.md).

### On a phone

<img src="docs/2-phone.png" width="260" alt="A computer's screen on a phone: the picture, a button above it and two below">

The picture is a trackpad, as in Chrome Remote Desktop: a finger moves the pointer from where it is, wherever it touches.

| Fingers | Do |
| --- | --- |
| tap; with two; with three | click; right click; middle click |
| hold still for a moment, then move | drag: the phone buzzes and the pointer changes colour |
| the pin at the lower left | holds the mouse button until you press it again |
| two, moved together | scroll |
| two, apart or together | zoom; one that stays then moves the picture |

Over the edge of a window the pointer shows which way it can be pulled. The keyboard button brings the phone's keyboard, with a
row for esc, tab, the arrows and the computer's own modifiers; the place you type in stays in sight above it. **Trackpad**
behind the round button can be turned off for this device: then a tap clicks where it touches, a long press clicks right, and
fingers move the zoomed picture.

The video is encoded by the Mac's hardware (HEVC, or H.264 where the browser lacks it; H.264 on Windows) and decoded by the browser
(WebCodecs: a current Chrome, Edge, Safari or Firefox over https or on localhost; without it there is no picture). Only what
changed is sent, and what has been still for a quarter of a second follows without loss, so small text stays sharp.

It follows your line: as many pictures under way as the line holds, and fewer bits where it carries less. With the Mac's
encoder and text drawn for it, over a made-up line of 80 ms there and back and 20 Mbit/s, scrolling came with 60 pictures a
second, half of them within 54 ms; at 8 Mbit/s with 56, within 60 ms. A whole new window takes 0.2 to 0.5 s there.

Measured on an M5 Max, from the change on the screen to the picture's arrival on the same Mac (your network comes on top):

| | Pictures a second | Data | Delay |
| --- | --- | --- | --- |
| nothing moves | 0 | 0 | |
| typing, 1680 by 2000 | 8 | 1.4 Mbit/s and stills | 10 ms |
| scrolling text, 1680 by 2000 | 50 | 5.2 Mbit/s | 9 ms |
| a whole 3456 by 2234 screen with some movement | 26 | 1 Mbit/s and stills | 19 ms |

The driver took 5 to 9 % of one processor core meanwhile.

## What it can't do

- **Tested on macOS 26.4 on Apple silicon only.** It is built for macOS 14 and newer; the Intel half ran under Rosetta, not
  on an Intel Mac. It uses functions of macOS that Apple does not document, so any macOS update may break parts of it.
- **Shortcuts for the front window** (cmd+S, cmd+B) are disabled by most apps while they are behind. Setting a field's text
  works, saving a document may not.
- **A window that was never in front** may take no keys, Electron apps' above all. Replacing a field's text works there.
- **A key an app has no use for makes the Mac beep.** Where nothing takes keys, none is sent.
- **Hovering** does nothing in the background, so there is no tool for it.
- **Electron apps** say what is in their windows only after they are asked; the driver asks, and they stay a little slower
  until they are restarted. Chrome and its relatives are asked too, until the driver ends. Safari and Firefox were not tried.
- **Windows on other desktops** can be read, pressed by element and typed in, but not clicked. A minimized window often
  gives no picture.
- **A lot of text into an app that takes only keys** goes one character after the other, at most 4,000 at once.
- **A locked screen**: nothing is read, shown or typed, and it can't be unlocked from here. The login window, sleep, protected
  video and password fields that keep other programs' keys out were not tried.
- No sound, no files.

## Windows

For Windows 11 on x64, as a Radius machine or an SSH host. There is nothing to grant: Windows asks for no permissions.
**Someone has to be signed in at the PC's screen, as the same user your Pi's connection runs as**; without that the tools say
so, and wait.

As a Radius machine, pi-env runs in the signed-in desktop and starts the driver there. A program started over SSH has no
desktop: there the driver gets into yours with Windows' own means, a scheduled task that runs only while you are signed in,
without administrator's rights, deleted again as soon as it has started.

What works while another window is in front, tried with each of these:

| Kind of app | press, menus | type | keys | scroll | click at a point |
| --- | --- | --- | --- | --- | --- |
| classic (7-Zip, Character Map, dialogs) | yes; menu bars and boxes without opening them | yes | yes, shortcuts too | yes | yes |
| Chromium (Edge with web pages) | yes | yes, rich text too | yes, shortcuts too | yes | yes |
| Electron (VS Code) | yes | not tried | not tried | not tried | not tried |
| Explorer | yes, its menus open above other windows | yes, in its search | no | not tried | no |
| Notepad of Windows 11 | yes, its menus open above other windows | yes | yes, in the text | not tried | no |
| Calculator (from the Store) | yes | no field there | no | nothing to scroll | no |

In all of these the window in front, the keyboard, the pointer and the order of the windows stayed as they were. Pictures of
covered windows work in all of them.

- **Newer apps (WinUI, UWP) take keys and clicks only in front.** Windows gives them no other way in. The driver says so and
  sends nothing; press and type with a field named still work.
- **A long text into a rich field of a web page** goes letter by letter and may not be done in the 40 seconds a request has:
  give it in parts.
- **A menu that opens** shows above your windows for a moment, but it doesn't take your keyboard. It needs `mayDisturb` all the
  same, and is always closed again.
- **All windows of one app count as that app**: with one Notepad in front, the others are left alone too.
- **Programs run as administrator** can't be read or operated: Windows keeps ordinary programs away from them, and this
  doesn't work around it. On the screen people see them. While one is in front nobody controls the PC from afar, and a click
  on one behind is refused and said so. **The lock screen and Windows' prompts for an administrator's yes** are not even
  seen.
- **A key for a row** of a classic list goes only to one that is chosen: the list would do it to whatever is. 7-Zip's rows
  can't be pressed; there send up and down without naming a row, and look what is chosen.
- **Minimized windows** have no picture. In a classic list of thousands of rows the middle comes slowly, or not at all.
- **While the screen is locked** or shows such a prompt nothing is shown, read or done, and a view ends.
- **An app that hangs** is said to hang, and holds up only what was asked of it.
- **Several people** can watch and control it at once, as on a Mac. Windows lets four programs copy one screen at a time; all
  viewers of one Pi count as one.
- **A click where an app names nothing** says whether the window looked different after it (`pictureChanged`).
- **An app that comes to the front by itself** for what an agent did is sent back behind the one that was there. Windows does not
  always let the driver do that; the answer says how it went.
- **Typing on the screen** waits for the app after each letter: Notepad and other newer apps lose letters otherwise. A long
  paste takes its time, and holds the others up meanwhile. On our slow test PC about one letter in 500 still went wrong in
  Notepad: look at what you typed there.
- **The screen** is H.264, encoded by the graphics card where Windows offers that, else by the processor. A display turned on
  its side can't be shown. On a Mac's keyboard cmd is Ctrl.
- **Nothing on the PC shows that it is watched**, and there is no menu to end it as on a Mac. The person there can lock the
  screen: that ends every view. The driver notices the PC's own mouse and keys from its start to its end, to stay out of
  their way ([SECURITY.md](SECURITY.md)).

**Tried on one virtual PC only** (Windows 11, no graphics card, emulated on another processor, so its times say nothing). Not
tried: a real PC, any graphics card's encoder, a monitor that sleeps, a view that comes back once the screen is unlocked, a display that changes its
size, several displays, scaling other than 100 %, a touchpad, a touch screen, a left-handed mouse, a keyboard layout other
than US English, Remote Desktop, Windows 10 (the driver starts from version 2004 on), Windows on ARM.

What is left on the PC: the driver, one file in `%LOCALAPPDATA%\Pi\badlogic.mac-cu\`, ended and replaced as on a Mac.

## Linux

For [Omarchy](https://omarchy.org) 4 on x86-64, as This device, a Radius machine or an SSH host; any other Linux with a Hyprland
that is set up in Lua may do. There is nothing to grant, but for now
[the driver has to be built](#on-linux-build-the-driver-first). **Someone has to be signed in at the PC's screen, as the same
user your Pi's connection runs as**; a connection over SSH finds that desktop by itself.

**While the screen is locked nothing is read, shown or typed**, and Omarchy locks it by itself after a while. To have agents
work while you are away, keep it awake: `omarchy toggle idle stay-awake`.

It asks the apps themselves, through the accessibility Linux has for screen readers (AT-SPI). Keys go to the one window through
Hyprland, whichever has the focus. What works while another window is in front, tried with each of these:

| Kind of app | read | press | menus, boxes | type | keys | scroll |
| --- | --- | --- | --- | --- | --- | --- |
| Chromium: web pages | yes | yes | a page's boxes without opening them | yes | yes | yes, to the pixel |
| Chromium: its own bars | yes | yes | yes, its menu opens above other windows | yes, the address too | yes | nothing to scroll |
| Electron (Slack's sign-in page) | yes | not tried | yes, they open above other windows | not tried | not tried | not tried |
| Qt Quick (Omarchy's Files) | yes, not its list of files | yes | yes | not tried | yes | by its scroll bar, roughly |
| Qt Widgets (CMake) | yes | yes | items by name, `Help > About` | not tried | not tried | not tried |
| GTK 4 (Zenity) | yes | yes | yes, a list opens for a moment | yes | not into a field by name | not tried |
| LibreOffice | yes, a document's text too | yes | without opening them | yes | yes | yes |
| GTK 3 (Remmina) | yes | not tried | a box without opening it | not tried | not tried | not tried |
| terminals (foot) | no: use `screenshot` | no | no | yes | yes | with `mayDisturb` |

The window in front, the keyboard, the pointer and the order of the windows stayed as they were. Pictures of covered windows
work, and of those on other workspaces too, where all but a click and the wheel works as well.

- **The first time an agent reads a window the desktop's accessibility is turned on** (`toolkit-accessibility`, which screen
  readers turn on too), **and stays on.** Most apps tell what they show at once. A browser or an Electron app that was running
  already does only once it was started again: until then the tools say so.
- **Keys wait for a pause of your hands**, a third of a second, and stop when you go on. The app you work in sees its keyboard
  go and come for each key, and may fold a list you had open. What you type goes where you type it.
- **A click, and the wheel where an app has no other way to scroll, take the pointer along** for a tenth of a second, and need
  `mayDisturb`. A place another window or the bar covers is refused.
- **A window an app opens comes to the front**, as Hyprland does with every new one. The one before gets the keyboard back, where
  the new one is there soon enough, and the answer says so.
- **All windows of one app count as that app**; a web app of Omarchy's is an app of its own beside the browser.
- **Emoji** arrive in Chromium and Electron apps cut in half, as those take them from no keyboard. Agents are refused them there;
  typed on the screen from afar they come out wrong. Everywhere else, and with every other character, it goes well.
- **On the screen** Command, or the Windows key, is Super, so Omarchy's own shortcuts work, as far as your browser lets go of them.
  The video is H.264, encoded by the processor. A display that sleeps is woken; one that is turned or scaled works.
- **What the driver can't tell there:** what the pointer looks like (it shows as an arrow on a phone), where the text cursor is
  (so a phone's keyboard may cover it), and that the person at the PC holds a mouse button without moving it.
- **Nothing on the PC shows that it is watched.** The person there can lock the screen: that ends every view.
- **Windows a rule keeps from being shared** (`no_screen_share`, as Omarchy has for password managers) are black in every picture.

Measured on a virtual display of 1920 by 1080 on a Ryzen with 32 threads, from Hyprland's picture to its arrival on the same PC:

| | Pictures a second | Data | Delay | Of one processor core |
| --- | --- | --- | --- | --- |
| nothing moves | 0 | 0 | | 0 % |
| the pointer moves | 60 | 0.1 Mbit/s and stills | 9 ms | 39 % |
| a terminal scrolls | 56 | 0.5 Mbit/s and stills | 11 ms | 37 % |

Hyprland itself takes about as much again meanwhile, for the copies.

**Tried in Hyprland 0.57 with an NVIDIA card**, most of it on virtual displays. On one PC with two real monitors, one of them
scaled, agents worked with its apps and the video of both screens came; controlling the screen was not tried there. Not tried
at all: AMD's and Intel's cards, HDR, a touchpad, a touch screen, X11 apps, Firefox, a keyboard layout other than US English
at the PC itself, and Hyprland with its permissions turned on (`ecosystem:enforce_permissions`), where it will ask.

What is left on the PC, besides that setting: the driver, one file in `~/.cache/badlogic.mac-cu/`, ended and replaced as on a Mac.

## What is left on the Mac

One file: the driver, in `~/Library/Caches/badlogic.mac-cu/`. A new version replaces it, and older ones go after a day. The
driver runs only while it is used: it ends five minutes after the last use, at once when your Pi stops, the plugin is
reloaded or the connection closes, within a minute when the connection dies without a word, and after ten minutes when your Pi
hangs. Nothing it held stays held.

## Develop

```sh
npm install --ignore-scripts
npm run check
npm test
CHROMIUM_BIN=<a Chromium that decodes H.264> npm test   # the screen in a real browser too
```

The Mac's driver is Swift, in `driver/`, Windows' and Linux' are Rust, in `driver-windows/` and `driver-linux/`;
[docs/protocol.md](docs/protocol.md) says how the plugin talks to them. On a Mac with Xcode's command line tools `scripts/build-driver.sh` builds it and `node scripts/check-driver.mjs` checks it. To run your own
build, start Pi with `MAC_CU_DRIVER_MACOS=<the file>` in its environment: it is used as it is, and `status` says so.
`npm test` on that Mac also tries the driver's own rules (`test/mac-driver.test.ts`), where whatever runs it has both
permissions. It moves no pointer; it types, and opens a menu for a moment, in a small window of its own behind all others.
On Windows with Rust and Visual Studio's build tools `scripts/build-driver-windows.ps1` and
`scripts/check-driver-windows.mjs` do the same, `cargo test` in `driver-windows` runs its own tests, and
`MAC_CU_DRIVER_WINDOWS` names a build. `test/real-windows.test.ts` tries it all on a PC you name.

On Linux with Rust, a C++ compiler and nasm `scripts/build-driver-linux.sh` and `scripts/check-driver-linux.mjs` do the same,
`cargo test` in `driver-linux` runs its own tests, and `MAC_CU_DRIVER_LINUX` names a build. Where a Pi's environment is hard to
reach, `node scripts/use-driver-linux.mjs` has the Pi on this computer take the one built here for the released one: install the
plugin from this folder then. `test/real-linux.test.ts` reads a window of an app you name. The driver shares what knows nothing
of a system with Windows': `queue.rs`, `line.rs`, `pixels.rs`, `changes.rs` and `turn.rs` in `driver-windows/src/`.

### A new driver

The drivers are built on GitHub and downloaded from there, as most computers can't build them. The plugin runs exactly the ones
`driver.json` names, by version and SHA-256.

1. Raise `driverVersion` in `driver/wire.swift` (`driver-v9`) and commit.
2. `git tag driver-v9 && git push origin refs/tags/driver-v9`: the Driver workflow builds, checks and publishes it.
3. Put the tag and the SHA-256 it shows into `driver.json`, and commit.

For Windows the version is `DRIVER` in `driver-windows/src/wire.rs`, its tags are `driver-windows-v2` and so on; for Linux in
`driver-linux/src/wire.rs`, `driver-linux-v1` and so on.

## License

[MIT](LICENSE)

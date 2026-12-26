# Security

## Report a vulnerability

Privately, please, not in an issue: on GitHub, this repository's **Security** tab, **Report a vulnerability**. Say what
someone can do that they should not, how, and with which version of the plugin and of macOS, Windows or Hyprland.

## What the plugin protects

- **The rules are those of Pi Roam's terminals**, asked at each call and followed while a screen is open. An agent needs Work
  on the computer where it is; a person needs Use of it in the session to open, control or close its screen. With Read alone
  they see it for as long as someone with Use has its pictures there, and nothing they send reaches the computer. A right
  taken away or a sign-in ended ends it at once. Agents get nothing of a screen as a whole, only pictures of single windows.
- **Whoever only reads starts nothing** and learns nothing of people in other sessions.
- **Only the pinned driver is run.** The plugin runs the one driver whose SHA-256 is in `driver.json`: checked after the
  download, and again on the computer by the command that starts it. The one exception is a local build that whoever starts the
  Pi names in `MAC_CU_DRIVER_MACOS`, `MAC_CU_DRIVER_WINDOWS` or `MAC_CU_DRIVER_LINUX`.
- **The person at the computer wins.** Agents are refused the app in front, and everything while the screen is locked; an
  action under way stops when either comes. On a Mac, ending the recording in macOS's own menu ends every view and its
  control, and none starts again until someone who may use the Mac asks for it. Windows and Linux have no such menu: there the person
  can lock the screen, which ends every view, and while they use the mouse or keyboard nobody else's counts.
- **The driver sees the computer's own mouse and keys only to stay out of their way.** On a Mac from the first time someone
  controls the screen until it ends: it remembers when the last one came that was not its own, and asks macOS whether any
  button or key is down. On Windows from the driver's start to its end, so also while only agents use it: it remembers when the
  last one came, and which keys and buttons are down until they come up. While a program run as administrator is in front
  Windows tells it only that something was used, and when. On Linux, from the first time someone controls the screen or an agent
  acts until the driver ends, Hyprland tells it that the mouse or keyboard was used, and when: never which key, nor what is held.
  What is typed is neither kept nor sent.
- **What it asks macOS besides.** For an agent's action: when mouse and keyboard were last used, and whether a mouse button is
  down. While someone controls the screen: where the text cursor is in the app in front, its place alone, so a phone can keep
  it in sight.

A way around one of these is a vulnerability.

## What it does not protect

- **There is no right of its own to computer use.** Who may use a computer in a session has a shell there, and with this plugin
  its screen too, whole. Every agent has the tools on the computers it may work on, until someone turns them off in Settings.
- **An agent with the tools can do in apps what that computer's user can**, with everything the user is signed in to. That
  includes a browser signed in to your Pi: there the agent can do what that person may, also give itself more.
- **Whoever can write to such an agent can have it do that**, and so may text on a screen: a web page or a mail can hold
  instructions for the agent. The tools tell it not to follow them; that is advice, not a wall.
- **Someone who controls a screen** has that computer's mouse and keyboard, like someone sitting at it.
- **On a Windows PC or a Linux one nothing shows that its screen is watched.** Tell the people who use it.
- **Other programs of the same user on that computer** are not kept out. On a Mac, macOS gives its permissions to the program
  that runs your Pi's commands there, so other commands it runs have them too. On Linux Hyprland lets every program of the user
  see the screen, press keys and move the pointer, with or without this plugin.

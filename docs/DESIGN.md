# Sideroute interface

The logo shows one path bending into a tunnel. Extend that path across the
connection panel. The repeated arches sit on the right, leaving a quiet blue
area for the status. Below it, a switch belongs to a single app. The reader
can tell which apps take that path even when the tunnel is idle.

## Colour and shape

The mark runs from blue `#2563eb` to violet `#7c3aed`. Under white text the
illustration starts deeper, at `#1d51cc`. Reserve the gradient for the mark
and the connection or setup panel. Keep diagnostics on a solid surface.

| Role | Light | Dark |
|---|---|---|
| Window / surface | `#f5f6fc` / `#ffffff` | `#131521` / `#1e2232` |
| Text / secondary | `#161c36` / `#545f7c` | `#f4f5ff` / `#b5bdd2` |
| Action / text on action | `#454cd8` / `#ffffff` | `#a6adff` / `#171a32` |
| Off track / divider | `#707a94` / `#dce0ef` | `#969eb5` / `#383e55` |

Use at least 4.5:1 contrast for ordinary text and 3:1 for controls and focus.
In high contrast, replace the illustration with a solid selection colour and
use system colours. A switch moves its thumb. The tray arch contains a dash
when idle, an arrow while routing and an exclamation mark on trouble.

## Rhythm and type

Use Segoe UI on Windows and the desktop family on Linux. Set body text at
14–15 logical pixels, section titles at 15 semibold, the name at 21 and the
status at 25. Reserve 13–14 pixels in a monospace face for technical output. Use 24-pixel
outer margins, 8–12 between related elements, and radii of 8 for actions,
12 for groups and 14 for the illustration. Make the entire 52-pixel row a
target for its 38 × 22 switch. On short screens, tighten the gaps and move
Details into the footer. Keep both lists independently scrollable.

## Interaction and language

- Setup offers one primary action. Keep server codes masked and under
  Advanced options. Explain what survives an update or removal. A failure
  keeps the choices and offers a next step.
- Linux setup ends in the app. With no saved apps, show one sentence above
  Running apps. After the first choice, show Using Sideroute above Other
  running apps. Use the same headings in both trays and windows. Keep a
  closed app's rule visible across launches.
- Use the status for the connection and the switches for saved choices.
  Name the provider. Distinguish connecting, connected, missing setup and
  failure in words. Keep paths, sockets and reports behind explicit actions.
- Use short verbs in English and Turkish. Preserve names and accents. Keep
  the full app name available to assistive technology when the row elides.
  Tab moves between groups, arrows move within lists, Space or Enter changes
  a choice and Ctrl+F finds an app. Show a focus ring throughout.
- Change state immediately. Keep focus and scroll steady through refreshes.
  Use native menus, notifications and focus behaviour. No looping or
  decorative animation is needed, including in reduced motion mode.

The artwork and icons are original. See the [asset notices](../windows/THIRD-PARTY-NOTICES.txt).
Regenerate the Windows images and Linux tray copies with
`python3 windows/assets/make-icons.py` using `rsvg-convert`.

## Quick menu and VPN shortcut

Both mouse buttons open the same menu. Show selected apps first, including
saved rules for closed apps. A check means selected. The connection status
and arch describe whether traffic can flow. Keep a short list, with search
and the complete list one click away. The command must target the same app
even if processes start or exit while the menu is open.

Plasma needs the StatusNotifierItem flag `ItemIsMenu` to position both menus
on Wayland. [Qt always leaves it false](https://github.com/qt/qtbase/blob/dev/src/gui/platform/unix/dbustray/qstatusnotifieritemadaptor.cpp).
Use the distribution’s GIO bindings to export the Qt actions with that flag,
and to talk to the [shortcut portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.GlobalShortcuts.html).
The chooser stays available when there is no panel.

Ask once on a fresh install. Use the actual registration for labels. Keep the
old one until a replacement works. A system can report global conflicts,
but cannot predict every app’s local bindings.

- **Windows** suggests Ctrl+Shift+F10 to leave typing and paste alone. It
  takes a longer reach, often needs Fn on media keyboards and conflicts with
  [JetBrains Run in context](https://www.jetbrains.com/help/idea/reference-keymap-win-default.html).
  Ctrl+Shift+V is easier but pastes plain text or opens [VS Code preview](https://code.visualstudio.com/docs/languages/markdown).
  Keep the familiar, one-handed Ctrl+Alt+V on upgrade. It takes over Paste Special
  in [Excel](https://support.microsoft.com/en-us/excel/paste-options) and [PowerPoint](https://support.microsoft.com/en-us/accessibility/powerpoint/use-keyboard-shortcuts-to-create-powerpoint-presentations)
  and Introduce Variable in JetBrains. Windows 11 maps AltGr+V to ¢ on Turkish F,
  » on French Standard and @ on Polish 214. It produced no character on Turkish Q,
  German, French Legacy, Polish Programmers or US-International.
- Record only key presses delivered to the focused Windows button. Windows can
  send a global shortcut straight to its owner. Explain this while recording
  and check availability with [RegisterHotKey](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-registerhotkey) again on save.
- **Linux** suggests Meta+Alt+V. It preserves the Plasma habit and leaves
  Meta+V to the clipboard or GNOME notifications. The extra Meta key
  distinguishes the chord from AltGr. Check availability on the actual desktop.
- Record a single layout key (Win32 virtual key or Qt key), with modifiers.
  X11 resolves the keysym to a server keycode when binding and checks the
  focused window’s local XRes owner. Plasma uses KWin’s active window and
  KGlobalAccel’s saved action. Other Wayland desktops need the version 2
  portal and app registration. Only the chooser opens there.

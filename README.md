# iwdtray

A tray icon and GUI front-end for [iwd](https://iwd.wiki.kernel.org/) written in Rust.

![The iwdtray window in the Dark style](docs/screenshot-dark.png)
![The iwdtray window in the Light style](docs/screenshot-light.png)

## What it does

- **Nearby**: networks in range with signal, security and access points;
  connect, disconnect, rescan and filter. The connected network's link
  details (signal, live download and upload speeds, frequency, channel)
  are shown above the list and update every second.
- **Hidden**: join a network that doesn't broadcast its name.
- **Saved**: known networks, with auto-connect on or off, and forget.
- **Hotspot**: run the Wi-Fi card as an access point and see who joined.
- **Several adapters**: with more than one Wi-Fi adapter (a built-in card
  and USB ones, say), a menu in the title bar picks the one every tab
  shows and acts on, so one can run a hotspot while another stays online.
  The tray icon shows the best link, and its tooltip lists each adapter.
  An adapter that appears while another is online doesn't auto-connect
  until you pick a network for it, unless `[adapters] auto-connect-all =
  yes`.
- **Passwords**: when iwd needs a passphrase, a small prompt asks for it.
- **Styles**: dark and light, each in its own colours or yours (see
  [Styles](#styles)).

## How it runs

- `iwdtray` starts at login and controls the tray icon.
- `iwdtray-gui` is the GUI front-end. It only runs when the tray icon is clicked.

There are two binaries to keep memory use low. `iwdtray` is the only one
running 99% of the time, using about 8 MB of memory. `iwdtray-gui` only runs
while you use the GUI, and frees its memory when you close it. This is Linux:
no unnecessary processes holding resources for long periods of time.

iwdtray can be installed and run alongside other iwd front-ends such as
iwgtk. Each shows its own tray icon, and iwd sends password prompts to
whichever registered first.

<br>

## Requirements

The tray for your desktop environment needs the following packages. Most of the
environments below already have the required package(s) installed. The chart is
added as a resource just in case you experience any issues.

| Desktop | Packages |
|:---|:---|
| KDE Plasma | `plasma-workspace` |
| Xfce | `xfce4-panel` |
| LXQt | `lxqt-panel` |
| Cinnamon | `cinnamon`, `xapp` |
| MATE | `mate-panel` |
| GNOME | `gnome-shell-extension-appindicator` |
| Budgie | `budgie-desktop` |
| COSMIC | `cosmic-applets` |
| sway | `sway` |
| Hyprland, river, other wlroots | `waybar` or `ironbar` |
| i3, Awesome, other XEmbed trays | `snixembed` |

iwd must be running: `sudo systemctl enable --now iwd`.

## Configuration

`/etc/iwdtray/iwdtray.conf` is the global configuration file and lists every
setting. `~/.config/iwdtray/iwdtray.conf` is the local configuration file,
which overrides any settings in `/etc/iwdtray/iwdtray.conf`.

The tray icon picks up changes to `[tray colors]` as soon as either file is
saved; the window reads its settings each time it opens.

## Styles

The sun/moon button switches the window between dark and light. The palette
button beside it picks the style for the one showing:

- **Dark** or **Light**: the built-in colours, and the default.
- **Custom** uses your own colours. The edit button beside it opens a window
  with a colour box and hue, saturation and lightness sliders for each colour;
  the colour box also opens a colour picker. Changes show as you make them;
  Save keeps them, Cancel puts back the colours and the style you had. They
  are saved under `[dark theme colors]` and `[light theme colors]`, which can
  also be edited by hand.

Dark and light each remember their own style, so switching back and forth
keeps both. The choices are saved as `theme`, `dark-style` and
`light-style` under `[window theme]`.

## Permissions

Your user must be in the group that is allowed to control iwd, then log in
again:

| Distro | Group | Command |
|:---|:---|:---|
| Arch,&nbsp;Manjaro,&nbsp;EndeavourOS | `network`&nbsp;or&nbsp;`wheel` | `sudo usermod -aG network $USER` |
| Debian,&nbsp;Ubuntu,&nbsp;Mint | `netdev`&nbsp;or&nbsp;`sudo` | `sudo usermod -aG netdev $USER` |
| Fedora | `wheel`&nbsp;or&nbsp;`netdev` | `sudo usermod -aG wheel $USER` |
| Other | `netdev`&nbsp;or&nbsp;`wheel` | `sudo groupadd -f netdev && sudo usermod -aG netdev $USER` |

## Building

Needs Rust 1.92 or later, pkg-config and the GTK 4.12 (or later) development
files. The tests also need `dbus-daemon`.

```
cargo build --release
```

Install both binaries in the same directory. `scripts/install-user.sh` does
that for your user only, under `~/.local/lib/iwdtray`, and starts the tray at
login; `scripts/install-user.sh uninstall` removes it.

On Arch, run `makepkg -si` in `packaging/arch`. It builds the release tagged
on GitHub, not your checkout.

`scripts/build-packages.sh` builds a `.deb` for Ubuntu 24.04+ and Debian 13+,
and an `.rpm` for Fedora 44+, into `packaging/out`, from the last commit (not
uncommitted changes). It needs podman.

### Screenshots

The screenshots in `docs` show a fake iwd with made-up networks, so no real
network names or addresses are published. To retake them, run the fake iwd
and point the window at it, with a scratch settings folder so your own
settings aren't used or changed:

```
cargo run -p mock-iwd --example serve      # prints a bus address
mkdir -p /tmp/shots/iwdtray
printf '[window theme]\ntheme = dark\n' > /tmp/shots/iwdtray/iwdtray.conf
DBUS_SYSTEM_BUS_ADDRESS=<address> XDG_CONFIG_HOME=/tmp/shots \
    target/release/iwdtray-gui
```

## Licence

GPL-3.0-or-later

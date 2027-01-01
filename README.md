# enzimOS mobile shell

The phone's system UI for enzimOS on Android phones: Home, the lock screen, the Control Center and
notifications, the app switcher, and the Settings, Phone and Clock apps. It is an
[enzUI](https://github.com/enz1m/enzui) / [iced](https://github.com/enz1m/enzim-iced) Wayland client
that runs in the phone's Arch Linux ARM chroot and talks to the Android side
([enzimos-mobile-host](https://github.com/enz1m/enzimos-mobile-host)) over its hardware bridge.

<table>
  <tr>
    <td align="center"><a href="docs/screenshots/lock.webp"><img src="docs/screenshots/lock.webp" width="200" alt="The lock screen with the time, weather and notifications"></a><br><sub>Lock screen</sub></td>
    <td align="center"><a href="docs/screenshots/home.webp"><img src="docs/screenshots/home.webp" width="200" alt="Home with the weather widget, apps and the dock"></a><br><sub>Home</sub></td>
    <td align="center"><a href="docs/screenshots/control-center.webp"><img src="docs/screenshots/control-center.webp" width="200" alt="Control Center with Wi-Fi, Bluetooth, quick toggles and notifications"></a><br><sub>Control Center</sub></td>
    <td align="center"><a href="docs/screenshots/in-call.webp"><img src="docs/screenshots/in-call.webp" width="200" alt="The call screen with Mute, Keypad, Speaker and Record"></a><br><sub>Phone</sub></td>
  </tr>
</table>

`services/enzimos-phone` holds `enzimos-phoned`, the phone services D-Bus daemon (`dev.enzim.Phone1`:
calls, messages, contacts, SIMs), its client API, and `enzimos-sudo`, the on-screen `sudo`.

Build, install and develop from the workspace that
[enzimos-mobile-installer](https://github.com/enz1m/enzimos-mobile-installer) sets up:

```sh
tools/dev/build_shell.sh && tools/dev/deploy_shell.sh        # the shell
tools/dev/build_services.sh && tools/dev/deploy_services.sh  # the phone services
```

The shell pins the `enzimos-mobile` branches of enzUI and iced in `Cargo.toml`.

Licensed under the [MIT License](LICENSE). `assets/lucide/` holds a Lucide icon (ISC).

## Community

Questions, ideas or something to show? Join the [enzimOS forum](https://forum.enzim.dev).

# enzimOS mobile shell

The phone's system UI for enzimOS on Android phones: Home, the lock screen, the Control Center and
notifications, the app switcher, and the Settings, Phone and Clock apps. It is an
[enzUI](https://github.com/enz1m/enzui) / [iced](https://github.com/enz1m/enzim-iced) Wayland client
that runs in the phone's Arch Linux ARM chroot and talks to the Android side
([enzimos-mobile-host](https://github.com/enz1m/enzimos-mobile-host)) over its hardware bridge.

`services/enzim-phone` holds `enzim-phoned`, the phone services D-Bus daemon (`org.enzim.Phone`:
calls, messages, contacts, SIMs), its client API, and `enzui-sudo`, the on-screen `sudo`.

Build, install and develop from the workspace that
[enzimos-mobile-installer](https://github.com/enz1m/enzimos-mobile-installer) sets up:

```sh
tools/dev/build_shell.sh && tools/dev/deploy_shell.sh        # the shell
tools/dev/build_services.sh && tools/dev/deploy_services.sh  # the phone services
```

The shell pins the `enzimos-mobile` branches of enzUI and iced in `Cargo.toml`.

Licensed under the [MIT License](LICENSE). `assets/lucide/` holds a Lucide icon (ISC).

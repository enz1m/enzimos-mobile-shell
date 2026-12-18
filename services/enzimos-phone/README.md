# enzim phone services (`dev.enzim.Phone1`, API v1.9)

The one way apps on an enzim phone use the phone: text and picture messages, calls (with hold,
swap and conference), call history, contacts (read and edit), SIMs, device status (battery,
network, sound mode), vibration and torch, Android's notifications, location, motion and
environment sensors, the camera (photos, live video, recording with sound; zoom, focus, torch,
exposure), the microphone (normal, call-processed or unprocessed), and
system settings — each sensitive part behind a one-time user prompt. Apps talk to a D-Bus service; they never touch Android (which runs the modem
underneath) or the compositor's private bridge.

```
 your app ──D-Bus──▶ enzimos-phoned ──"phone" topic──▶ compositor bridge ──JNI──▶ Android telephony
 (Linux, chroot)     (this crate)     (private, may change)                     (may change per version)
```

- **Stable for apps.** Interfaces are versioned (`dev.enzim.Phone1.*`). Within v1, things are only
  ever added. A breaking change ships as `dev.enzim.Phone2.*` alongside v1.
- **One place to adapt.** Everything that knows about the bridge or Android lives in
  `src/phoned/android.rs`. When Android changes how SMS, calls or contacts are reached, that
  file (and the compositor's Java side) changes; apps don't.
- **No cost when unused.** D-Bus starts `enzimos-phoned` on the first call
  (`dbus/dev.enzim.Phone1.service`). Once running it is one thread blocked on two sockets
  (~1 MB RSS): no timers, no polling. The compositor sends it only call-state changes and
  "messages changed", never per-gesture or window traffic, so it does not wake while the
  phone is in use or asleep.
- **Revisions.** `Revision` (on `dev.enzim.Phone1`) counts additions within v1: 0 = 1.0, 1 = 1.1,
  2 = 1.2, 3 = 1.3, 4 = 1.4, 5 = 1.5, 6 = 1.6, 7 = 1.7, 8 = 1.8, 9 = 1.9.
- **Permissions.** The first time an app uses something private, the system asks the user (a
  full-screen prompt: Allow / Don't allow / Not now). The answer is remembered per app
  (executable) and can be changed in Settings → Security & Lockscreen → App permissions.
  Refused calls fail with `org.freedesktop.DBus.Error.AccessDenied`.

  | Asks for | Covers |
  |---|---|
  | messages | Messages, MultimediaMessages |
  | calls | Calls methods (Dial, Answer, History, …), CallControl |
  | contacts | Contacts, ContactsEditor |
  | notifications | Notifications |
  | location | Location.Start / Last |
  | camera | Camera.TakePhoto / OpenStream / StartRecording and the camera controls |
  | microphone | Microphone.OpenStream, recordings with sound, and any Linux app recording from PulseAudio |
  | settings | SystemSettings setters |
  | calendar | Calendars |

  Free for every app: Device, Sims, SimStatus, Sensors, Location.Status, Camera.List, and all
  properties (e.g. call state). The system UI and the built-in apps are trusted.
  Check it before using a newer member if you support older systems.
- **Cached lists.** `Messages.List` and `Calls.History` are kept until the phone side reports a
  change; contacts and SIMs are re-read at most every 5 minutes.

## Reference

Bus: the session bus · name `dev.enzim.Phone1` · object `/dev/enzim/Phone1`.
`sim` arguments take a `Sim.id`, or `-1` for the phone's default.

### `dev.enzim.Phone1`
| Member | Type | |
|---|---|---|
| `Version` | property `u` | API major version (1) |
| `Revision` | property `u` | additions within v1 (1 = 1.1; absent = 0) |
| `Available` | property `b` | the phone side is reachable |

### `dev.enzim.Phone1.Messages`
| Member | Signature | |
|---|---|---|
| `List()` | → `a(ssxb)` | `(address, body, timestamp_ms, incoming)`, newest first |
| `Send(address, body, sim)` | `ssi` → | send a text |
| `MarkRead(address)` | `s` → | mark a conversation read |
| `Open(address)` | `s` → | show the conversation in the Messages app (`""` = new message) · 1.1 |
| `Changed` | signal | a text arrived or was sent: call `List` again |

### `dev.enzim.Phone1.Calls`
| Member | Signature | |
|---|---|---|
| `Dial(number, sim)` | `si` → | place a call; the system shows its call screen |
| `Answer()` / `HangUp()` | → | answer / end or decline |
| `SetMuted(b)` / `SetSpeaker(b)` | `b` → | during a call |
| `SendDtmf(digits)` | `s` → | touch tones `0-9 * #` |
| `History()` | → `a(sssxu)` | `(number, name, kind, timestamp_ms, duration_s)`; kind: incoming, outgoing, missed, rejected, blocked, voicemail, unknown |
| `HistoryDetailed()` | → `a(sssxuss)` | `History` plus `(app, app_package)`: the Android app the call was in ("WhatsApp"), `""` for the phone's own calls · 1.7 |
| `State` | property `s` | `idle`, `ringing`, `dialing`, `active` |
| `Number`, `Name` | property `s` | the other party |
| `Muted`, `Speaker` | property `b` | |

Property changes are announced with the standard `org.freedesktop.DBus.Properties.PropertiesChanged`.

### `dev.enzim.Phone1.Contacts`
| Member | Signature | |
|---|---|---|
| `List()` | → `a(ss)` | `(name, number)`, by name |
| `Lookup(number)` | `s` → `s` | contact name for a number, `""` if unknown (matches the last 9 digits, so formatting and country prefix don't matter) · 1.1 |

### `dev.enzim.Phone1.Sims`
| Member | Signature | |
|---|---|---|
| `List()` | → `a(iisb)` | `(id, slot, name, default_for_messages)`, by slot |

### `dev.enzim.Phone1.SimStatus` · 1.1
| Member | Signature | |
|---|---|---|
| `Status()` | → `a(issibs)` | `(id, carrier, network, signal, roaming, number)` per active SIM; network `5G`/`4G`/`3G`/`2G`/`""`, signal 0–4 bars (-1 unknown). Live, not cached |

### `dev.enzim.Phone1.Device` · 1.1
Read-only properties, each announced through `PropertiesChanged` (no polling needed):

| Property | Type | |
|---|---|---|
| `BatteryLevel`, `Charging` | `i`, `b` | 0–100 |
| `WifiEnabled`, `WifiConnected`, `WifiName`, `WifiSignal` | `b b s i` | signal 0–4 bars, -1 when not connected |
| `MobileData`, `AirplaneMode`, `Online` | `b` | `Online`: Wi-Fi or mobile data is up and airplane mode off |
| `BluetoothEnabled`, `BluetoothConnected`, `BluetoothDevice` | `b b s` | |
| `RingerMode`, `DoNotDisturb` | `s b` | `normal` / `vibrate` / `silent` |
| `Torch`, `TorchAvailable` | `b` | |
| `DarkMode` | `b` | the system appearance |
| `Model`, `AndroidVersion` | `s` | |

| Method | Signature | |
|---|---|---|
| `Vibrate(ms)` | `u` → | 1–1000 ms |
| `SetTorch(on)` | `b` → | `NotSupported` error when no torch is available |

### `dev.enzim.Phone1.Notifications` · 1.1
Notifications posted by **Android** apps (Linux apps post theirs with the standard
`org.freedesktop.Notifications`, which the shell provides).

| Member | Signature | |
|---|---|---|
| `List()` | → `a(ssssxb)` | `(key, app, title, text, timestamp_ms, clearable)`, newest first |
| `Dismiss(key)` | `s` → | `InvalidArgs` if no clearable one has that key |
| `DismissAll()` | → | every clearable one |
| `Changed` | signal | the list changed (in Rust: `enzimos_phone::notifications::NotificationsProxy::receive_changed`) |

## Using it

Shell:
```sh
gdbus call --session --dest dev.enzim.Phone1 --object-path /dev/enzim/Phone1 \
    --method dev.enzim.Phone1.Messages.List
gdbus call --session --dest dev.enzim.Phone1 --object-path /dev/enzim/Phone1 \
    --method dev.enzim.Phone1.Calls.Dial '+15550100' -1
```

More:
```sh
# battery and network, then watch for changes
gdbus call --session --dest dev.enzim.Phone1 --object-path /dev/enzim/Phone1 \
    --method org.freedesktop.DBus.Properties.GetAll dev.enzim.Phone1.Device
gdbus monitor --session --dest dev.enzim.Phone1
```

Rust (this crate as a library; pick zbus's runtime feature in your app):
```rust
let conn = zbus::Connection::session().await?;
let messages = enzimos_phone::MessagesProxy::new(&conn).await?;
for m in messages.list().await? {
    println!("{}: {}", m.address, m.body);
}
let mut changed = messages.receive_changed().await?; // new texts
```

Python (`dbus-next`, `pydbus`, GLib's `Gio.DBusProxy`…) or any other D-Bus binding works the
same way: the interfaces are introspectable.

### `dev.enzim.Phone1.Location` · 1.2
| Member | Signature | |
|---|---|---|
| `Status()` | → `(bb)` | (location turned on, allowed) |
| `Start(interval_ms, precise)` | `ub` → | your request: `Updated` about every `interval_ms` (≥ 500); `precise` may use GPS, else a cheaper fix |
| `Stop()` | → | end your request |
| `Last()` | → `(b(dddddxs))` | newest known fix without tracking: (have one, fix) |
| `Updated(fix)` | signal `(dddddxs)` | `(latitude, longitude, altitude, accuracy, speed, bearing, timestamp_ms, provider)`; NaN / -1 when unknown |

### `dev.enzim.Phone1.Sensors` · 1.2
| Member | Signature | |
|---|---|---|
| `List()` | → `a(sss)` | `(kind, name, vendor)` of the sensors this phone has |
| `Start(kind, interval_ms)` | `su` → | your request: `Reading` at most every `interval_ms` (≥ 20) |
| `Stop(kind)` | `s` → | |
| `Reading(kind, values, timestamp_ms)` | signal `sadx` | accelerometer / gravity / linear_acceleration m/s² (x,y,z), gyroscope rad/s, magnetometer µT, orientation degrees (azimuth 0–360, pitch, roll), light lux, proximity cm, pressure hPa, steps since boot |

**Requests (Location, Sensors):** Android runs only what running apps asked for, at the fastest
interval any of them wants. A request ends when your app disconnects from the bus (exits),
pauses while your app is suspended in the background and resumes when it runs again (checked
every 10 s, only while requests exist). Sensors also pause while the screen is off.

### `dev.enzim.Phone1.Camera` · 1.2
| Member | Signature | |
|---|---|---|
| `List()` | → `a(sssuu)` | `(id, facing, width, height)`; facing `back` / `front` / `external` |
| `TakePhoto(id, path)` | `ss` → `s` | full-resolution JPEG from camera `id` (`""` = back), saved at `path` (`""` = `~/Pictures/IMG_<ms>.jpg`); returns the path. ~3 s (focus and exposure settle first). Android only lets the foreground app use the camera, so it works while the screen is on |

### `dev.enzim.Phone1.CallControl` · 1.2
| Member | Signature | |
|---|---|---|
| `Hold()` / `Resume()` | → | put the live call on hold / take the held one back |
| `Swap()` | → | switch between the live and the held call |
| `Merge()` | → | join them into a conference (if the network allows) |
| `Calls` | property `a(isssbibb)` | `(id, number, name, state, conference, members, can_hold, can_merge)`; state `ringing` / `dialing` / `active` / `held` / `ended` |

### `dev.enzim.Phone1.ContactsEditor` · 1.2
| Member | Signature | |
|---|---|---|
| `Entries()` | → `a(xsss)` | `(id, name, number, label)` |
| `Add(name, number, label)` | `sss` → `x` | saved to the phone's own address book; label `mobile` / `home` / `work` / `other` |
| `Update(id, name, number)` | `xss` → | `""` leaves a field as it is |
| `Delete(id)` | `x` → | |

### `dev.enzim.Phone1.MultimediaMessages` · 1.2
| Member | Signature | |
|---|---|---|
| `ListAll()` | → `a(ssssxbsa(xss))` | texts and picture messages: `(kind, address, body, subject, timestamp_ms, incoming, status, attachments)`; kind `sms` / `mms`, status `""` / `sending` / `failed`, attachment `(part_id, mime, name)` |
| `SaveAttachment(part_id, path)` | `xs` → `s` | `""` = `~/Downloads/<name>` |
| `Send(to, body, subject, files, sim)` | `asssasi` → | picture / group message; photos are shrunk to the carrier's limit and turned upright |

Incoming picture messages are downloaded and stored automatically (this phone is the default SMS
app); `Messages.Changed` fires when one arrives or a send finishes. Needs mobile data for MMS
(as on any phone).

### `dev.enzim.Phone1.Camera` · live video (1.3)
| Member | Signature | |
|---|---|---|
| `OpenStream(id, width, height, fps, format)` | `suuus` → `(huusu)` | a connected socket (`h`) streaming frames, and what you got: `(fd, width, height, format, fps)`. `format` `i420` (raw) or `jpeg`; nearest size the camera has; fps ≤ 30. Close the socket to stop (the camera turns off). One app at a time; while the screen is on |

Frames: a 16-byte header — `u32` LE magic `0x465A4E45` ("ENZF"), `u32` LE payload length, `u64` LE
timestamp µs — then the payload: I420 (Y plane `width×height`, then U and V at half width and
height, tightly packed) or one JPEG. Length 0 = keep-alive. Frames you don't read in time are
dropped, so you always get recent ones. On this phone: 640×480 I420 ≈ 14.4 fps, 1280×720 JPEG ≈ 13.8 fps.

```python
r, fds = bus.call_with_unix_fd_list_sync("dev.enzim.Phone1", "/dev/enzim/Phone1",
    "dev.enzim.Phone1.Camera", "OpenStream", GLib.Variant("(suuus)", ("", 640, 480, 15, "i420")),
    None, 0, 30000, None, None)
f = os.fdopen(fds.steal_fds()[r.unpack()[0]], "rb", buffering=0)   # steal: no stray copy
```

### `dev.enzim.Phone1.SystemSettings` · 1.3
| Member | Signature | |
|---|---|---|
| `RequestAccess()` | → `b` | ask now (e.g. behind a "Grant access" button) instead of on the first change |
| `SetWifi`, `SetBluetooth`, `SetMobileData`, `SetAirplaneMode`, `SetAutoBrightness`, `SetDoNotDisturb`, `SetAutoRotate`, `SetNightLight` | `b` → | |
| `SetBrightness(level)` | `d` → | 0.0–1.0 |
| `SetVolume(stream, level)` | `su` → | `media` / `ring` / `alarm`, 0–100 |
| `SetRingerMode(mode)` | `s` → | `normal` / `vibrate` / `silent` |
| `SetScreenTimeout(seconds)` | `u` → | 15–1800 |
| `Brightness`, `AutoBrightness`, `MediaVolume`, `RingVolume`, `AlarmVolume`, `AutoRotate`, `NightLight`, `ScreenTimeout` | properties | current values, PropertiesChanged; Wi-Fi / Bluetooth / data / airplane / ringer / DND are on `Device` |

### `dev.enzim.Phone1.Permissions` · 1.3 (system UI only)
`List() → a(sssb)` `(app_id, app_name, category, allowed)`, `Set(app_id, category, allowed)`,
`Forget(app_id, category)`. Other callers get AccessDenied.

### Camera recording · 1.4
| Member | Signature | |
|---|---|---|
| `StartRecording(id, width, height, fps, with_sound, path)` | `suuubs` → `(uu)` | hardware H.264 (+ AAC sound) in an MP4, nearest size the camera records; returns the size. `path` `""` = `~/Videos/VID_<ms>.mp4`. A stream can be open at the same time (preview) |
| `StopRecording()` | → `s` | saves; returns the path. If your app exits while recording, it is stopped and saved anyway |
| `Recording` | property `b` | |

### `dev.enzim.Phone1.Microphone` · 1.4
| Member | Signature | |
|---|---|---|
| `OpenStream(rate, channels)` | `uu` → `(huus)` | a pipe of raw s16le PCM (8000–48000 Hz, 1–2 channels) until you close it: `(fd, rate, channels, "s16le")` |
| `Active` | property `b` | the phone's microphone is on (someone records) |

**Ordinary Linux apps** need none of this: PulseAudio's default input is the phone's microphone
("Microphone", source `android_mic`). Recording from it is enough — the same permission prompt
appears for the app the first time, a refused app's recording is cut off, and the microphone
runs only while someone records.

**Screen off:** while anything records or streams (camera or microphone), Android shows an
ongoing "in use" notification and keeps the access alive with the screen off (start while the
screen is on). On this phone: microphone and a 15 fps camera stream kept going after the screen
went off.

### Camera controls · 1.5
While a stream or a recording is on (they act on the running camera):

| Member | Signature | |
|---|---|---|
| `Controls()` | → `(ddbbddd)` | (min zoom, max zoom, torch, tap to focus, exposure min, max, step in EV) — on this phone 1–10×, torch, focus, −4…+4 EV in ⅙ steps |
| `SetZoom(ratio)` | `d` → `d` | clamped to the range; returns what is used |
| `SetTorch(on)` | `b` → | the light next to the lens (Device.SetTorch can't while the camera is open) |
| `FocusAt(x, y)` | `dd` → | focus and meter at a point of the frame (0–1, frames as delivered); holds until `AutoFocus` |
| `AutoFocus()` | → | back to continuous autofocus |
| `SetExposure(ev)` | `d` → `d` | exposure compensation, clamped; returns what is used |

Controls reset when the camera closes.

### Microphone processing · 1.5
| Member | Signature | |
|---|---|---|
| `OpenStreamWithMode(rate, channels, mode)` | `uus` → `(huus)` | `default` (the phone's normal processing), `voice` (for calls: echo cancelling, noise suppression, automatic gain where the phone has them) or `raw` (unprocessed) |
| `Processing()` | → `(bbbb)` | what the phone has: (echo cancelling, noise suppression, automatic gain, truly unprocessed input) — here: yes, yes, no, yes |
| `Mode` | property `s` | `""` (off), `default`, `voice`, `raw` |

PulseAudio offers the same three as input devices, so Linux apps pick them like any microphone:
`android_mic` "Microphone" (default), `android_mic_voice` "Microphone (calls: echo and noise
cancelling)", `android_mic_raw` "Microphone (unprocessed)". The phone has one microphone: with
recordings on several at once, voice processing wins, then default, then raw. Echo cancelling
works against the phone's own speaker output, which includes Linux apps' sound (it plays through
Android).

### `dev.enzim.Phone1.AndroidApps` · 1.6
Links a Linux app can't open itself, for the Android app that takes them: an OAuth login answering
the Android app that started it (its own scheme), an app link, `intent:` and `market:` links. As
on Android, a web link goes to an app only when the app is verified (or approved by the user) for
its domain; browsers never take a link here. No permission: like opening any link. `CallBack` · 1.7.

| Member | Signature | |
|---|---|---|
| `HandlerFor(uri)` | `s` → `s` | the name of the Android app that would open it, `""` if none would |
| `Open(uri)` | `s` → `b` | open it in that app, in the shell's Android frame; false if no app takes it |
| `CallBack(package, number, name)` | `sss` → `b` | call back in the Android app a call was in (`HistoryDetailed`'s `app_package`): the contact's own call entry in that app (WhatsApp's voice call), else the app itself; false if it isn't installed |

### `dev.enzim.Phone1.Calendars` · 1.8
The phone's calendars: the ones synced from CalDAV servers (Settings → Contacts & calendars) and
Android apps' own (Android's calendar store). Events go both ways as iCalendar (a VCALENDAR with
one VEVENT: a series with its RRULE and EXDATEs, or a single event; floating times are the phone's
zone). A change reaches the account's server through its sync, which the change starts. A series
is changed as a whole (one occurrence moved: EXDATE on the series plus a new event). Calendar has
it without a prompt (system grant). Reminders of these events are posted by the phone itself.

| Member | Signature | |
|---|---|---|
| `List()` | → `a(xsssb)` | (id, name, account, colour `#RRGGBB`, writable) |
| `Events(from_ms, to_ms)` | `xx` → `a(xxs)` | (id, calendar, iCalendar) of the events with a time in the range (at most three years) |
| `Add(calendar, ics)` | `xs` → `x` | a new event in a calendar → its id |
| `Update(id, ics)` | `xs` → | replace an event (a series: all of it) |
| `Delete(id)` | `x` → | |

### `dev.enzim.Phone1.TextsLater` · 1.9
Texts sent later: the phone sends each at its time (an exact Android alarm), whether or not the app
that scheduled it still runs. Needs the "messages" permission.

| Member | Signature | |
|---|---|---|
| `Schedule(address, body, sim, at_ms)` | `ssix` → `x` | send it at `at_ms` (ms since 1970) from `sim` (`-1`: the default for texts) → its id |
| `List()` | → `a(xssx)` | (id, address, body, at_ms) of the texts still waiting, soonest first |
| `Cancel(id)` | `x` → | |

### `dev.enzim.Phone1.Blocking` · 1.9
| Member | Signature | |
|---|---|---|
| `Block(number)` | `s` → | Android's blocked numbers: no more calls or texts from it ("messages" permission) |

### `dev.enzim.Phone1.Admin` (administrator commands; not part of the app API)
`sudo` for the apps' ordinary user: `enzimos-sudo` (`src/sudo`, installed as `/usr/local/bin/sudo`)
is its client. Every command is shown to the user (the command and the app that asks) and runs only
when allowed, each time; never while the phone is locked or in a call.

| Member | Signature | |
|---|---|---|
| `Run(argv, cwd, env, stdin, stdout, stderr)` | `assashhh` → `u` | asks, then runs `argv` as root in its own process group with the caller's fds and only its TERM / LANG / LC_* / COLUMNS / LINES / NO_COLOR; → a job id. Refused: `AccessDenied` |
| `Wait(id)` | `u` → `i` | the job's exit status (128 + signal when killed); only the caller that started it |
| `Signal(id, signal)` | `ui` → | SIGINT, SIGTERM, SIGHUP, SIGQUIT, SIGTSTP, SIGCONT or SIGWINCH to the job; only its caller. A caller that leaves the bus sends SIGHUP |

## Not covered

Ideas, not requested: manual focus distance / white balance, choosing the microphone (bottom /
top / headset) explicitly.

## Who uses what

- **Apps** (the built-in Phone and Messages apps included) use this API only.
- **The system UI** (enzimos-mobile: lock screen, in-call screen, Control Center, Settings) is the
  privileged part of the OS and keeps its direct bridge channel for system control (window
  management, the in-call controls, its own settings pages). It also shows the permission
  prompts (`dev.enzim.Shell1.Consent`) and owns the decisions.

## Building / installing

```sh
tools/dev/build_services.sh     # cross-compiles enzimos-phoned (aarch64, ~1.3 MB)
tools/dev/deploy_services.sh    # installs it, enzimos-sudo (as sudo) + the D-Bus activation file into the chroot
```
Installed files: `/usr/local/bin/enzimos-phoned`, `/usr/local/bin/enzimos-sudo` (and `sudo` → it),
`/usr/share/dbus-1/services/dev.enzim.Phone1.service`.

## Adding to the API

1. Add the method / signal / property to the proxy trait in `src/lib.rs` (inside the current
   version; never change or remove existing members).
2. Implement it in `src/phoned/main.rs`, with the Android-side call in `src/phoned/android.rs`.
3. If the compositor has to send something new, add it to the bridge's "phone" topic
   (`broadcast_phone_state` / `broadcast_phone_event` in `hardware_bridge.rs`), so the service
   still only wakes for what it needs.

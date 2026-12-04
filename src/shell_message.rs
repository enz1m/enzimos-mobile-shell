//! Everything the shell reacts to: input, timers, bridge events, results of its tasks (PhoneShell::update)

use super::*;

#[derive(Debug, Clone)]
pub(crate) enum Message {
    WindowOpened(window::Id, ShellWindowKind),
    /// A shell window's size (the Home window's is the screen's: `screen`)
    WindowResized(window::Id, Size),
    Bridge(BridgeEvent),
    LinuxNotif(notifications::LinuxNotifEvent),
    Tick,
    HoldCheck,
    SliderSettleTick,
    HeadsUpTick,
    DismissNotification(String),
    ToggleNotifGroup(String),
    NotifExpandTick,
    LockFrameTick,
    /// A frame of the lock screen's keypad opening / closing
    LockPadTick,
    ConsentAsk(consent::ConsentRequest),
    /// The desktop portal needs the UI (portal.rs)
    Portal(portal::PortalNote),
    ConsentAnswer(u32, &'static str),
    PermsLoaded(Vec<enzim_phone::PermissionEntry>),
    PermSet(String, String, bool),
    PermForget(String, String),
    /// A control that changed nothing (a stepped slider dragged within its step)
    Noop,
    /// Close the App Library's long-press popup
    CloseDrawerMenu,
    /// One of an app's shortcuts (its desktop entry's actions) from a long-press popup
    LaunchAppAction(String, usize),
    /// What an Android app opened (the link or file) and its default Linux app's desktop id, if
    /// one was found
    OpenFromAndroid(String, Option<String>),
    /// Put an app on Home from the App Library's popup (the nearest free cell of the page shown)
    AddAppToHome(String),
    NotifSetting(notif_history::NotifSettingMsg),
    /// Settings → Appearance → Liquid glass slider
    SetGlassTuning(GlassField, f32),
    ResetGlassTuning,
    /// Settings → Appearance → Control Center & App Library glass slider
    SetPanelFx(PanelField, f32),
    ResetPanelFx,
    /// Settings → Appearance → Liquid glass switches
    SetGlassOption(GlassOpt, bool),
    SetGlassClockOpacity(f32),
    ToggleNightLight,
    /// (which, schedule: 0 off / 1 sunset–sunrise / 2 custom)
    SetSchedule(SchedKind, u8),
    /// (which, start?, minutes after midnight)
    SetScheduleTime(SchedKind, bool, u16),
    ToggleCcTile(String),
    SetCcNotificationsBelow(bool),
    MoveCcTile(String, i32),
    ResetCcTiles,
    ToggleBatterySaver,
    ToggleBatteryPercent,
    ToggleReduceMotion,
    ToggleScreenOffAnim,
    ToggleScreenOnAnim,
    ToggleKeyboardHaptics,
    SetDrawerIconSize(f32),
    SetDrawerColumns(u8),
    StackAnimTick,
    SplashTick,
    NightLightWarmth(f32),
    NightLightFlush,
    ClearNotifGroup(Vec<String>),
    ClearAllNotifications,
    DismissHeadsUp,
    NotifSwipeStart(String),
    NotifSwipeMove(Point),
    NotifFlingTick,
    NotifSwipeEnd,
    /// A finger is held on a notification (opens its options sheet after a moment)
    NotifHoldTick,
    /// The notification options sheet (long press)
    NotifMenu(notif_prefs::NotifMenuMsg),
    RecentSwipeStart(u32),
    RecentSwipeMove(f32),
    RecentSwipeEnd,
    // Lockscreen & Security
    LockScreenNow,
    UnlockScreen,
    ShowLockPad,
    /// A tap on the Lock Screen (not on a notification stack): the PIN pad
    LockTap,
    /// No PIN: a tap only nudges "Swipe up to unlock" (the flick up from the bottom unlocks)
    LockHint,
    HideLockPad,
    LockPinDigit(&'static str),
    LockPinBackspace,
    /// The lock screen's emergency keypad: open / close, a digit, delete, Android's verdict on the
    /// number, call
    LockEmergency(bool),
    LockEmergencyDigit(&'static str),
    LockEmergencyDelete,
    LockEmergencyChecked(String, bool),
    LockEmergencyCall,
    /// Medical ID (settings page, lock screen card)
    Medical(medical_id::MedicalMsg),
    /// The keypad's Enter (after a reboot: Android's PIN, any length, goes to Android)
    LockPinEnter,
    /// Android's answer to `UnlockAndroid`: ok | wrongpin <timeout ms> | err …
    AndroidUnlockAnswer(String),
    TriggerBiometricAuth,
    OpenBiometricEnroll,
    ToggleLockscreenEnabled,
    ToggleFingerprintUnlock,
    ToggleHideLockscreenNotifs,
    OpenNotificationApp(String),
    NotifAction(u32, String),
    /// An Android notification's button (its shell key, action index); a reply one opens a field
    AndroidNotifAction(String, i32),
    NotifReplyText(String),
    NotifReplySend,
    NotifReplyCancel,
    /// A notification's one-time code to the clipboard
    CopyCode(String),
    /// A banner's Reply (its Android key): the shade opens with the reply field
    BannerReply(String),
    DismissVolumeHud,
    /// The HUD's "…": every stream's slider
    ExpandVolumeHud,
    ToggleMuteMedia,
    BeginPinSetup,
    CancelPinSetup,
    PinSetupDigit(&'static str),
    PinSetupBackspace,
    SavePinSetup,
    RemovePin,
    // Incoming & Active Call Screen
    CallAnswer,
    /// The calling app's own screen (an app's call), in the Android frame over the call screen
    CallOpenApp,
    /// Back to the call screen from the app
    CallShow,
    CallHangup,
    CallToggleMute,
    CallToggleSpeaker,
    CallToggleKeypad,
    /// Hold / resume, swap to the held call, merge the two (phone services `calls.*`)
    CallOp(&'static str),
    CallOpDone(Option<String>),
    /// Call screening and the answering machine
    Screen(crate::call_screen::ScreenMsg),
    /// Phone Link
    Link(crate::link::LinkMsg),
    QuickShare(crate::quickshare::QsMsg),
    Dav(crate::dav_view::DavMsg),
    /// Today's events for the Home calendar widget
    CalendarToday(Vec<crate::home_calendar::TodayEvent>),
    /// AI: settings, writing tools, Ask
    Ai(crate::ai_view::AiMsg),
    /// Focus modes
    Focus(crate::focus::FocusMsg),
    /// The apps' work in progress, looked at again
    ActivityTick,
    /// The first-start screens
    Welcome(crate::welcome::WelcomeMsg),
    /// Recorder and Reminders
    Recorder(crate::recorder::RecMsg),
    /// A contact's ringtone
    ContactTone(crate::contact_tone::ToneMsg),
    /// The Wi-Fi hotspot
    Hotspot(crate::hotspot::HotMsg),
    /// Passwords
    Passwords(crate::passwords::PwMsg),
    /// Lock an app behind the PIN (or not); an app's PIN was given: open it
    LockApp(String, bool),
    /// Messages: send later
    SmsLater(crate::sms_later::LaterMsg),
    AppUnlocked(String),
    Reminders(crate::reminders::RemMsg),
    /// The search index, built
    SearchIndex(std::sync::Arc<crate::search::Index>),
    /// Settings → About: collect logs for a bug report, and where they went
    CollectLogs,
    /// Messages: which conversations show; block a sender (Android's blocked numbers)
    SmsFilter(u8),
    BlockSender(String),
    /// Settings → Battery: battery care read, and set (enabled, mode 1 adaptive / 3 limit, limit)
    BatteryCare(Option<serde_json::Value>),
    BatteryCareSet(bool, i32, i32),
    LogsCollected(Result<std::path::PathBuf, String>),
    /// The "Call ended" moment is over
    CallEndedDone,
    CallDtmf(&'static str),
    SimulateIncomingCall,
    // Shade & Drawer
    ToggleShade(ShadeTab),
    CloseShade,
    /// The Screenshot tile: the Control Center slides away, then the frame is taken
    TakeScreenshot,
    ScreenshotNow,
    /// Redraws the lock screen's timer countdown
    LockTimerTick,
    /// The screenshot preview was tapped (opens Photos)
    ScreenshotPreviewTap,
    /// The preview's own buttons: share the screenshot, delete it
    ScreenshotPreviewShare,
    ScreenshotPreviewDelete,
    /// A finger on the heads-up banner: down / moved (its y), lifted (the app to open on a tap)
    BannerDown(f32),
    BannerDrag(f32),
    BannerUp(String),
    /// The banner's action button (notification id, action key)
    HeadsUpAction(u32, String),
    /// Screen recording: the tile (options, or stop while recording), the sound picked, start
    /// (the countdown), each second, started or not, stop, and the file made or the error
    /// The share sheet (share_sheet.rs); files to share (a notification's Share)
    Share(crate::share_sheet::ShareMsg),
    ShareFiles(Vec<std::path::PathBuf>),
    /// Voice typing (dictation.rs): the keyboard's microphone, cancel, a redraw while listening,
    /// what was recognised
    DictateToggle,
    DictateCancel,
    DictateTick,
    DictateDone(Result<String, String>),
    /// What was recognised, typed a moment after the take (the keyboard's strip back first)
    DictateType(String),
    ScreenRecordTile,
    ScreenRecordSound(screen_record::Sound),
    ScreenRecordStart,
    ScreenRecordCancel,
    ScreenRecordTick,
    ScreenRecordStarted(Result<(), String>),
    ScreenRecordStop,
    ScreenRecordStopped(Result<std::path::PathBuf, String>),
    /// The PNG was saved (its file name) or could not be
    ScreenshotSaved(Result<String, String>),
    /// A browser download was copied into ~/Downloads (its path there), or could not be
    WebDownloaded(web_downloads::Event),
    OpenDrawer,
    CloseDrawer,
    OpenSearch,
    DrawerSearchChanged(String),
    // OSK
    ToggleOsk,
    CloseOsk,
    OskKey(u32, bool),
    /// Type text no key code spells (emoji, accented letters)
    OskText(String),
    /// Show the emoji / accent panel, or the letters again
    OskExtra(Option<OskExtra>),
    OskToggleShift,
    OskToggleSymbols,
    OskDeleteDown,
    /// The space bar: finger down at x, moved to x, lifted
    OskSpaceDown(f32),
    OskSpaceDrag(f32),
    OskSpaceUp,
    /// A letter key: finger down (its label), lifted on it (types it), or the bubble goes
    OskKeyDown(String),
    OskKeyTap(u32, bool),
    OskKeyUp,
    /// A letter key still held after a while (its label, when it went down): alternates
    OskKeyHold(String, Instant),
    /// An alternate chosen from a held key's row
    OskAltChosen(String),
    /// A letter key without a key code of its own lifted (committed as text)
    OskTextTap(String),
    /// The globe key: the keyboard's next language
    OskNextLanguage,
    /// A letter key went down at (x, y) in the keyboard (the touch model's point)
    OskKeyDownAt(String, f32, f32),
    /// The finger moved while on a letter key (keyboard pixels): a glide, past a little way
    OskGlide(f32, f32),
    /// Suggestions arrived (request number)
    OskSuggestions(u64, Vec<enz_keyboard::Candidate>),
    /// A suggestion tapped (its place in the strip)
    OskPick(usize),
    /// The suggestions / the tools row
    OskToggleTools,
    /// Ask the predictions again (after a language change)
    OskRefresh,
    /// The emoji panel: a tab, an emoji typed
    OskEmojiTab(usize),
    /// The symbols' second page on / off
    OskToggleSymbols2,
    OskEmoji(String),
    /// The emoji panel's skin tone
    OskEmojiTone(u8),
    /// The emoji search: open / close, a letter (`\u{8}` deletes)
    OskEmojiSearch(bool),
    OskEmojiSearchKey(char),
    /// Paste the copied text the strip offers
    OskPasteClip,
    /// The clipboard panel: paste entry i, forget them all
    OskClipPaste(usize),
    OskClipClear,
    /// A strip suggestion pressed / let go (a long press removes it)
    OskStripDown(usize),
    OskStripUp(usize),
    /// Settings → Apps → Default apps
    DefaultApps(default_apps::DefaultAppsMsg),
    /// The held delete's own chain (by when it went down: a later press starts a new one)
    OskDeleteRepeat(Instant),
    OskDeleteUp,
    // Hardware & Settings
    ToggleWifi,
    ToggleBluetooth,
    ToggleFlashlight,
    ToggleAutoRotate,
    ToggleAirplane,
    ToggleMobileData,
    ToggleDnd,
    ToggleAutoBrightness,
    BrightnessChanged(f32),
    VolumeChanged(&'static str, f32),
    SetRingerMode(&'static str),
    SetScreenTimeout(i32),
    ToggleTime24h,
    /// Settings → System and the Android-backed rows
    Sys(system_view::SysMsg),
    TestHaptic,
    ToggleTheme,
    SelectWallpaper(usize),
    // Apps, Long-Press, Live Drag-Reorder & Drawer Grab
    PressStart(PressTarget),
    PressRelease(PressTarget),
    PointerMotion(Point),
    /// Every finger-down position (launch-animation origin)
    PointerDown(Point),
    PointerCancelled,
    HomeDragMove(Point),
    HomeDragEnd,
    HomeSlideTick,
    JiggleTick,
    LaunchAppById(String),
    DrawerSubmit,
    /// A finger lifted anywhere (may have flung a list)
    TouchLifted,
    SetLockClockStyle(u8),
    /// A notification card on the Lock Screen tapped (its shell key)
    LockNotifTap(String),
    SetLockClockFont(&'static str),
    SetLockClockColor(u8),
    SetUiFont(&'static str),
    /// Settings → Apps: the texting app ("" built-in, "chats")
    SetMessagesApp(String),
    ToggleLockGlance,
    DrawerSearchClear,
    /// Return in Settings search: open the first result
    SettingsSearchSubmit,
    PlaceGrabbedAt(usize),
    PlaceGrabbedEnd,
    CancelGrab,
    ShowAppInfo(String),
    CloseContextMenu,
    // Built-in views (Settings, Phone, Messages)
    OpenBuiltin(BuiltinView),
    CloseBuiltin,
    DialDigit(&'static str),
    DialBackspace,
    PlaceCall(String),
    /// Phone: open / close a Recents or Contacts row's actions (its key)
    PhoneExpand(Option<String>),
    /// Phone → Contacts search
    ContactQuery(String),
    /// Settings → Sound: ringtone / notification / alarm sounds
    Sound(sound_view::SoundMsg),
    /// Settings → Connected Devices → App Link on / off, a new pairing code
    ToggleAppLink,
    ToggleDesktopMode,
    AppLinkNewCode,
    /// Phone → Recents: missed calls only
    RecentsMissedOnly(bool),
    /// Copy a phone number to the clipboard
    CopyNumber(String),
    /// Recents: call back in the Android app the call was in (package, number, name)
    CallBackInApp(String, String, String),
    /// A short notice at the bottom (status_toast)
    Toast(String),
    /// Favourites widget: (number, open a message instead of calling)
    ContactTap(String, bool),
    PeopleLoaded(Vec<bridge::ContactEntry>, Vec<bridge::CallLogEntry>),
    WifiLoaded(Vec<WifiNetworkEntry>),
    BtDevicesLoaded(Vec<bridge::BtDeviceEntry>),
    Android(android_view::AndroidMsg),
    Clock(clock_app::ClockMsg),
    Mobile(mobile_view::MobileMsg),
    /// Settings → Fingerprints
    Fp(fingerprints_view::FpMsg),
    /// Settings → Security → Android screen lock
    AndroidLock(android_lock_view::AlMsg),
    /// Phone keypad: call from the next SIM
    CycleCallSim,
    /// App Library list scrolled: is it at the very top?
    DrawerScrolled(bool),
    /// The Control Center's page (controls + notifications): its content height, its visible
    /// height, its scroll offset (whichever changed; the others None)
    ShadeScrollMetrics(Option<f32>, Option<f32>, Option<f32>),
    DrawerKbTick(Instant),
    OskLeft(window::Id),
    /// Settings app: show this page (deep link from the shell)
    /// App mode: a request from the shell (see `settings_app` for the format)
    AppRequest(String),
    /// Settings app: Back (Alt+Left from the compositor's Back)
    SettingsKeyBack,
    ToggleWifiDetails,
    WifiDetailsLoaded(Vec<bridge::DetailEntry>),
    /// The connected network's details: a random MAC address, or the device's own
    ToggleWifiMacRandom,
    SmsLoaded(Vec<bridge::SmsEntry>),
    SimsLoaded(Vec<bridge::SimEntry>),
    /// Messages: send from the next SIM
    CycleSmsSim,
    SmsToChanged(String),
    SmsBodyChanged(String),
    SendSmsNow,
    OpenSmsThread(String),
    NewSms,
    CloseSmsThread,
    RefreshWifi,
    Theme(enzui_core::theme_file::integration::ThemeEvent),
    // Home pages & widgets
    PageTick,
    /// The desktop asks for an app (its desktop-entry id): started as a phone app, shown there
    DesktopLaunch(String),
    /// A banner on the desktop was clicked: open what a tap on the phone's banner opens
    DesktopNotifClick(crate::desktop_notify::Open),
    PageDragEnd,
    HomeScrolled(f32),
    OpenWidgetGallery,
    OpenCustomize,
    GallerySize(WidgetSize),
    AddWidget(WidgetKind),
    CloseHomeSheet,
    EditWidget(u32),
    RemoveWidget(u32),
    ResizeWidget(u32, WidgetSize),
    /// Resize handle pressed (uid, widget rect on its page)
    WidgetResizeStart(u32, iced::Rectangle),
    WidgetOpt(u32, WidgetOptMsg),
    WeatherLoaded(String, Result<home::WeatherData, String>),
    /// The weather location search (edit sheet): typed text; results for search `n`
    PlaceQuery(String),
    /// Open / close the editor's location view
    PlaceSearchOpen(bool),
    PlaceResults(u64, Result<Vec<home::Place>, String>),
    SysTick,
    EditHomeScreen,
    EnterHomeEdit,
    ExitHomeEdit,
    ToggleEditMenu,
    RemoveHomeItem(String),
    /// A website shortcut (`enzim-web-…`): removed from Home and deleted
    DeleteWebShortcut(String),
    // Appearance
    SetIconSize(f32),
    SetIconShape(u8),
    SetHomeColumns(u8),
    ToggleHomeLabels,
    SetPanelGlass(u8),
    /// The Settings page scrolled (its offset)
    SettingsScrolled(f32),
    /// Settings → Appearance → Style
    SetShellStyle(shell_style::ShellStyle),
    SetFrameColor([u8; 3]),
    SetFrameSide(f32),
    SetFrameRadius(f32),
    SetAccent(Option<u32>),
    SetCorners(usize),
    SetTextScale(f32),
    SetControlSize(usize),
    /// Apps' bottom bars: a floating glass pill (true) or the solid bar (false)
    SetFloatingNav(bool),
    ToggleNavButtons,
    SetSchemeStyle(theme_palette::Style),
    SetSchemeSeed(theme_palette::Seed),
    MusicTick,
    MusicLoaded(Option<music::NowPlaying>),
    MediaControl(music::MediaCmd),
    SetThemeMode(enzui_core::theme_file::document::ModePreference),
    SetAppScale(String, f32),
    SetSuspendAfter(u64),
    SettingsSearch(String),
    SetHibernateAfter(u64),
    OpenAppSettings(String),
    ToggleBackgroundAllowed(String),
    ToggleAppNotifications(String),
    ForceStopApp(String),
    // App switcher (compositor-rendered cards)
    ToggleSwitcher,
    LifecycleTick,
    CloseSwitcher,
    SwitcherClearAll,
    // WM
    WmHome,
    WmBack,
    WmFocus(u32),
    WmClose(u32),
    CloseAllWindows,
}

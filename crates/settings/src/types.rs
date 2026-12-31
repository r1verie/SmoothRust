//! Shared UI row, command, action, prompt, and geometry types for rust-settings.

use crate::{audio, bright, ext, menu, net, overview, power, sidebar, wifi, wu};
use windows_sys::Win32::Foundation::RECT;

pub(crate) enum Row {
    /// On when the DWORD equals `on_when`; a missing value counts as `default`.
    Toggle { label: String, key: &'static str, name: &'static str, on_when: u32, default: u32 },
    Info(String, String),
    /// A click does `Op`; the value shown is read live.
    Cycle(String, fn() -> String, Op),
    /// Volume (speakers, microphone, one app) or brightness; an app slider also has its icon (file, index).
    Slider(String, Dial, Option<(String, i32)>),
    /// A row that does `Cmd` on a click; the value is shown dim on the right.
    Item(String, String, Cmd),
    /// One of the four slots of the display-arrangement picture; every slot draws its own quarter of it.
    Arrange(u8),
    /// A network adapter; a click shows or hides its details (the Info rows after it) when `bool` is set.
    Adapter(net::Adapter, bool),
    /// A section title above a group of rows (not clickable).
    Header(String),
    /// A switch whose state is read live (None: no such device, drawn disabled); a click does `Op`.
    Switch(String, fn() -> Option<bool>, Op),
    /// A visible Wi-Fi network and its status text: a click connects (asking for a password when it has no profile),
    /// a right click disconnects or forgets a saved one.
    Wifi(wifi::Net, String),
    /// Wraps a row with a muted second-line description inside `ROW_H`.
    /// A status that cannot be clicked: label, text, colour (green check: done).
    State(String, String, Tone),
    /// A right-click menu extension: its switch blocks or unblocks the CLSID; a click elsewhere expands its details.
    Menu(menu::Entry),
    /// A compact, indented detail line under an expanded right-click menu entry.
    Detail(menu::Detail),
    /// An optional Windows update, or all of them (command, title, picked): its switch picks it for "Install selected".
    Optional(Cmd, String, bool),
    /// One of the four slots of the wallpaper's picture, drawn like `Arrange`.
    Preview(u8),
    /// A line of the pictures in the chosen folder, in one of its `gallery::LINE_ROWS` rows.
    Walls(Vec<crate::wall::gallery::Pic>, u8),
    Hint(Box<Row>, String),
}
/// What a slider sets.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) enum Dial {
    Sound(audio::Src),
    Bright,
}

impl Dial {
    pub(crate) fn level(self) -> Option<f32> {
        match self {
            Dial::Sound(src) => audio::volume(src),
            Dial::Bright => bright::level(),
        }
    }
    pub(crate) fn set(self, v: f32) {
        match self {
            Dial::Sound(src) => audio::set_volume(src, v),
            Dial::Bright => bright::set(v),
        }
        if self == Dial::Sound(audio::Src::Out) {
            overview::set_volume(v);
        }
    }
}
/// A slider being dragged and the ends of its bar (device px).
/// How a `Row::State` shows its value: good (green with a check) or needs a look (accent).
#[derive(Clone, Copy)]
pub(crate) enum Tone {
    Good,
    Todo,
}

pub(crate) struct Drag {
    pub(crate) dial: Dial,
    pub(crate) l: i32,
    pub(crate) r: i32,
}

#[derive(Clone, Copy)]
pub(crate) enum Op {
    Res,
    Hz,
    Mute,
    MicMute,
    Orient,
    Scale,
    Hdr,
    AdaptiveBrightness,
    Monitor,  // which display the rows below act on
    Topology, // extend / duplicate / one screen only
    Primary,  // make the selected display the main one
    Screen, Sleep,
    Lid { battery: bool, actions: power::LidActions },
    SaverAt, // the battery level at which Windows turns energy saver on
    Plan,
    PowerMode,
    Radio,  // Wi-Fi on/off
    Hidden, // asks for the name of a hidden network
    Nop, // a live value that does nothing when clicked
    OutDev, // playback device
    InDev,  // recording device
    AppOut(u32), // the playback device of one app (its process)
    Proxy,  // asks for the proxy address
    Pac,    // asks for the proxy script address
    DnsAdapter, DnsPreset, DnsCustom, IpMode, IpCustom, // adapter IPv4 and DNS configuration on the Network page
    Bt,     // Bluetooth radio
    Air,    // airplane mode
    Hot,    // mobile hotspot on/off
    HotName, // asks for the hotspot's network name
    HotPass, // asks for the hotspot's password
    PictureScreen, PictureFit, // which display "Choose a picture…" acts on, and how the picture is laid over it
    DeskColor, // a solid color as the desktop background
    WallpaperLink, // the picture behind the link on the clipboard
    FwDomain, FwPrivate, FwPublic, SmartScreen, Pua, EdgeSmartScreen, EdgePua,
}

#[derive(Clone)]
pub(crate) enum Cmd {
    Vpn(ext::Vpn),
    CleanTemp,
    EmptyBin,
    /// The uninstall command and the program's icon (file, index).
    Uninstall(String, Option<(String, i32)>),
    BtPair(String),
    BtDevice(String), // a paired device: click connects or disconnects, right click offers both and to remove it
    BtRemove(String), // its trash button: removes after a second click
    BtScan(bool), // whether the list of nearby devices is unfolded
    Portal,
    DisconnectWifi(wifi::Net), // drops the active WLAN connection of the network's adapter
    AppsSort,
    BtFiles(&'static str), // fsquirt.exe -send / -receive
    /// Opens a Windows Control Panel applet (e.g. `mmsys.cpl`) via `winrust_common::launch::program`.
    ControlApplet(&'static str),
    /// Opens Windows' own Settings at `uri`, whatever opens settings otherwise.
    NativeSettings(&'static str),
    /// Opens the Windows Network Connection Status (when `up`) or Properties dialog for an adapter GUID.
    AdapterStatus(String, bool),
    Check,
    Install(wu::Which),
    PickUpdate(String),
    PickAllUpdates, // every optional update
    /// The Clean-up page: picks this item, looks again, cleans what is picked.
    CleanPick(String), CleanLook, CleanRun,
    /// The Debloat page: picks a switch, does what is picked, picks everything to go back.
    DebloatPick(&'static str), DebloatApply, DebloatBack,
    Wallpaper, LockWallpaper, LockFromDesktop,
    /// Another folder of pictures; all of them, or only the first again.
    WallFolder, WallAll,
    /// This picture on the desktop.
    WallSet(std::path::PathBuf),
    /// Opens a site with free wallpapers in the browser.
    WallpaperSite(&'static str),
    /// Opens Windows' own page of default apps, at this registered app or at the top; `true`: it is already the default.
    DefaultApps(Option<&'static str>, bool),
    /// Opens a page of Windows' own Settings.
    WindowsPage(&'static str),
    /// Defender's command line tool with these arguments.
    Defender(&'static [&'static str]),
    /// Opens a page of Windows Security (`windowsdefender://`).
    DefenderUri(&'static str),
    /// Asks for a folder and scans it.
    ScanFolder,
    /// Shows this file in the file manager.
    Reveal(String),
}
pub(crate) struct Page {
    pub(crate) title: String,
    pub(crate) rows: Vec<Row>,
}

/// A display being dragged in the arrangement picture (desktop pixels).
pub(crate) struct ArrDrag {
    pub(crate) idx: usize,
    pub(crate) grab: (i32, i32), // pointer minus the display's corner
    pub(crate) cur: (i32, i32),  // where the corner is now
    pub(crate) moved: bool,
}

/// A drop-down list under a row: the values to choose from, the current one, and its animation.
pub(crate) struct Pick {
    pub(crate) op: Op,
    pub(crate) row: usize, // the row (or part of the overview) it belongs to
    pub(crate) at: RECT, // where that is (device px)
    pub(crate) items: Vec<String>,
    pub(crate) cur: Option<usize>,
    pub(crate) hover: Option<usize>,
    pub(crate) top: usize, // first visible item when the list is longer than PICK_MAX
    pub(crate) t0: std::time::Instant,
}

pub(crate) enum Prompt {
    Ssid,
    /// The proxy address (false) or the proxy script address (true).
    Proxy(bool),
    /// An 802.1X network: first the user name, then the password.
    EapUser(wifi::Net),
    EapPass(wifi::Net, String),
    /// The network and whether it is a hidden one (then an empty password means an open network).
    Key(wifi::Net, bool),
    /// The mobile hotspot's network name / password.
    HotName,
    HotPass,
    /// Custom DNS servers for the selected adapter (prefill text).
    Dns(String),
    /// Manual IPv4 address, prefix length, and optional gateway for the selected adapter (prefill text).
    Ipv4(String),
}

/// Desktop pixels <-> device pixels of the arrangement picture.
pub(crate) struct Map {
    pub(crate) s: f32,
    pub(crate) cx: f32,
    pub(crate) cy: f32,
    pub(crate) ox: f32,
    pub(crate) oy: f32,
}

impl Map {
    pub(crate) fn dev(&self, x: i32, y: i32) -> (i32, i32) {
        ((self.ox + (x as f32 - self.cx) * self.s) as i32, (self.oy + (y as f32 - self.cy) * self.s) as i32)
    }
    pub(crate) fn desk(&self, x: i32, y: i32) -> (i32, i32) {
        (((x as f32 - self.ox) / self.s + self.cx) as i32, ((y as f32 - self.oy) / self.s + self.cy) as i32)
    }
}

pub(crate) enum Act {
    Nav(sidebar::Nav),
    Part(usize, overview::Part, RECT),
    Track(i32),
    Flip(&'static str, &'static str, u32),
    Do(Op),
    Pick(Op, usize, RECT), // open the list of values of the row at this index and place
    Slide(Dial, i32),
    Cmd(Cmd),
    Arr(i32, i32),
    Wifi(wifi::Net),
    Adapter(String),
    /// Toggles the switch of a right-click menu handler (blocks or unblocks its CLSID).
    Menu(String, bool),
    /// Opens or closes the details of a right-click menu handler.
    MenuToggle(String),
    SecCard(usize),
    Home,
}

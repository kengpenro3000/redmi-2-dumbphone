use std::fs;
use std::io::{self, stdout, Read, Write};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::thread;
use std::time::Duration;
use chrono::{Local, Timelike};
use std::fmt::Write as FmtWrite;

mod calendar;
mod timer;

// =========================================================================
// SCREEN STATE & CONFIG MANAGEMENT
// =========================================================================
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum ScreenState {
    Screensaver,
    Menu,
    Calendar,
    Timer,
    Settings,
}

impl ScreenState {
    const ALL: [ScreenState; 5] = [
        ScreenState::Screensaver,
        ScreenState::Menu,
        ScreenState::Calendar,
        ScreenState::Timer,
        ScreenState::Settings,
    ];

    fn label(&self) -> &'static str {
        match self {
            ScreenState::Screensaver => "Заставка",
            ScreenState::Menu => "Меню",
            ScreenState::Calendar => "Календарь",
            ScreenState::Timer => "Таймер",
            ScreenState::Settings => "Настройки",
        }
    }

    fn description(&self) -> &'static str {
        match self {
            ScreenState::Screensaver => "Часы, дата, заряд и прогноз",
            ScreenState::Menu => "Сетка 2×3 для запуска приложений",
            ScreenState::Calendar => "Задачи по времени и дни рождения",
            ScreenState::Timer => "Учёт времени выполнения задач",
            ScreenState::Settings => "Вибрация, старт, сон и плитки",
        }
    }

    fn to_str(&self) -> &'static str {
        match self {
            ScreenState::Screensaver => "Screensaver",
            ScreenState::Menu => "Menu",
            ScreenState::Calendar => "Calendar",
            ScreenState::Timer => "Timer",
            ScreenState::Settings => "Settings",
        }
    }

    fn from_str(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "menu" | "меню" => ScreenState::Menu,
            "calendar" | "календарь" => ScreenState::Calendar,
            "timer" | "таймер" => ScreenState::Timer,
            "settings" | "настройки" => ScreenState::Settings,
            _ => ScreenState::Screensaver,
        }
    }

    fn cycle(&self, delta: isize) -> Self {
        let idx = Self::ALL.iter().position(|x| x == self).unwrap_or(0) as isize;
        let len = Self::ALL.len() as isize;
        let next = (idx + delta).rem_euclid(len) as usize;
        Self::ALL[next]
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum TileFunction {
    Screensaver,
    Calendar,
    Timer,
    Settings,
    Empty,
}

impl TileFunction {
    fn label(&self) -> &'static str {
        match self {
            TileFunction::Screensaver => "Заставка",
            TileFunction::Calendar => "Календарь",
            TileFunction::Timer => "Таймер",
            TileFunction::Settings => "Настройки",
            TileFunction::Empty => "Пусто",
        }
    }

    fn next(&self) -> Self {
        match self {
            TileFunction::Screensaver => TileFunction::Calendar,
            TileFunction::Calendar => TileFunction::Timer,
            TileFunction::Timer => TileFunction::Settings,
            TileFunction::Settings => TileFunction::Empty,
            TileFunction::Empty => TileFunction::Screensaver,
        }
    }

    fn to_str(&self) -> &'static str {
        match self {
            TileFunction::Screensaver => "screensaver",
            TileFunction::Calendar => "calendar",
            TileFunction::Timer => "timer",
            TileFunction::Settings => "settings",
            TileFunction::Empty => "empty",
        }
    }

    fn from_str(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "screensaver" | "заставка" => TileFunction::Screensaver,
            "calendar" | "календарь" => TileFunction::Calendar,
            "timer" | "таймер" => TileFunction::Timer,
            "settings" | "настройки" => TileFunction::Settings,
            _ => TileFunction::Empty,
        }
    }
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum ColorTheme {
    Default,
    Gruvbox,
    Srcery,
    Moonfly,
    Panda,
    TokyoNight,
}

impl ColorTheme {
    const ALL: [ColorTheme; 6] = [
        ColorTheme::Default,
        ColorTheme::Gruvbox,
        ColorTheme::Srcery,
        ColorTheme::Moonfly,
        ColorTheme::Panda,
        ColorTheme::TokyoNight,
    ];

    fn label(&self) -> &'static str {
        match self {
            ColorTheme::Default => "Стандарт",
            ColorTheme::Gruvbox => "Gruvbox",
            ColorTheme::Srcery => "Srcery",
            ColorTheme::Moonfly => "Moonfly",
            ColorTheme::Panda => "Panda",
            ColorTheme::TokyoNight => "Tokyo Night",
        }
    }

    fn to_str(&self) -> &'static str {
        match self {
            ColorTheme::Default => "default",
            ColorTheme::Gruvbox => "gruvbox",
            ColorTheme::Srcery => "srcery",
            ColorTheme::Moonfly => "moonfly",
            ColorTheme::Panda => "panda",
            ColorTheme::TokyoNight => "tokyo-night",
        }
    }

    fn from_str(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "default" | "стандарт" => ColorTheme::Default,
            "srcery" => ColorTheme::Srcery,
            "moonfly" => ColorTheme::Moonfly,
            "panda" => ColorTheme::Panda,
            "tokyo-night" | "tokyonight" | "tokyo_night" => ColorTheme::TokyoNight,
            _ => ColorTheme::Gruvbox,
        }
    }

    fn cycle(&self, delta: isize) -> Self {
        let idx = Self::ALL.iter().position(|x| x == self).unwrap_or(0) as isize;
        let len = Self::ALL.len() as isize;
        let next = (idx + delta).rem_euclid(len) as usize;
        Self::ALL[next]
    }

    fn palette_osc(&self) -> &'static str {
        match self {
            ColorTheme::Default => "\x1b]R",
            ColorTheme::Gruvbox => {
                "\x1b]P0282828\x1b]P1cc241d\x1b]P298971a\x1b]P3d79921\
                 \x1b]P4458588\x1b]P5b16286\x1b]P6689d6a\x1b]P7a89984\
                 \x1b]P8928374\x1b]P9fb4934\x1b]PAb8bb26\x1b]PBfabd2f\
                 \x1b]PC83a598\x1b]PDd3869b\x1b]PE8ec07c\x1b]PFebdbb2"
            }
            ColorTheme::Srcery => {
                "\x1b]P01c1b19\x1b]P1ef2f27\x1b]P2519f50\x1b]P3fbb829\
                 \x1b]P42c78bf\x1b]P5e02c6d\x1b]P60aaeb3\x1b]P7baa67f\
                 \x1b]P8918175\x1b]P9f75341\x1b]PA98bc37\x1b]PBfed06e\
                 \x1b]PC68a8e4\x1b]PDff5c8f\x1b]PE2be4d0\x1b]PFfce8c3"
            }
            ColorTheme::Moonfly => {
                "\x1b]P0080808\x1b]P1ff5454\x1b]P28cc85f\x1b]P3e3c78a\
                 \x1b]P480a0ff\x1b]P5cf87e8\x1b]P679dac8\x1b]P7c6c6c6\
                 \x1b]P8949494\x1b]P9ff5189\x1b]PA36c692\x1b]PBbfbf97\
                 \x1b]PC74b2ff\x1b]PDae81ff\x1b]PE85dc85\x1b]PFe4e4e4"
            }
            ColorTheme::Panda => {
                "\x1b]P0292a2b\x1b]P1ff2c6d\x1b]P219f9d8\x1b]P3ffb86c\
                 \x1b]P445a9f9\x1b]P5ff75b5\x1b]P66fc1ff\x1b]P7e6e6e6\
                 \x1b]P8676b79\x1b]P9ff4b82\x1b]PA6fe7d2\x1b]PBffcc95\
                 \x1b]PC6fc1ff\x1b]PDff9ac1\x1b]PEb084eb\x1b]PFffffff"
            }
            ColorTheme::TokyoNight => {
                "\x1b]P01a1b26\x1b]P1f7768e\x1b]P29ece6a\x1b]P3e0af68\
                 \x1b]P47aa2f7\x1b]P5bb9af7\x1b]P67dcfff\x1b]P7a9b1d6\
                 \x1b]P8414868\x1b]P9f7768e\x1b]PA9ece6a\x1b]PBe0af68\
                 \x1b]PC7aa2f7\x1b]PDbb9af7\x1b]PE7dcfff\x1b]PFc0caf5"
            }
        }
    }

    fn apply_to_vt(&self) {
        print!("{}", self.palette_osc());
        stdout().flush().ok();
    }
}

#[derive(Clone, Debug)]
struct AppConfig {
    vibration_enabled: bool,
    vibration_strength: u8,
    initial_screen: ScreenState,
    sleep_timeout_mins: u32,
    theme: ColorTheme,
    tiles: [TileFunction; 6],
}

fn get_config_path() -> PathBuf {
    if Path::new("/home/keng").exists() {
        let p = PathBuf::from("/home/keng/.config/phone-dashboard/config.ini");
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        return p;
    }
    if let Ok(home) = std::env::var("HOME") {
        let p = PathBuf::from(home).join(".config/phone-dashboard/config.ini");
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        return p;
    }
    PathBuf::from("/etc/phone-dashboard.ini")
}

impl AppConfig {
    fn effective_vibration(&self) -> u8 {
        if self.vibration_enabled {
            100
        } else {
            0
        }
    }

    fn default() -> Self {
        Self {
            vibration_enabled: true,
            vibration_strength: 100,
            initial_screen: ScreenState::Screensaver,
            sleep_timeout_mins: 5,
            theme: ColorTheme::Gruvbox,
            tiles: [
                TileFunction::Screensaver,
                TileFunction::Calendar,
                TileFunction::Settings,
                TileFunction::Timer,
                TileFunction::Empty,
                TileFunction::Empty,
            ],
        }
    }

    fn load() -> Self {
        let mut cfg = Self::default();
        let path = get_config_path();
        if let Ok(content) = fs::read_to_string(path) {
            for line in content.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((k, v)) = line.split_once('=') {
                    let k = k.trim();
                    let v = v.trim();
                    match k {
                        "vibration_enabled" => {
                            cfg.vibration_enabled = v.eq_ignore_ascii_case("true") || v == "1";
                        }
                        "vibration_strength" => {
                            if let Ok(val) = v.parse::<u8>() {
                                cfg.vibration_enabled = val > 0;
                            }
                        }
                        "initial_screen" => {
                            cfg.initial_screen = ScreenState::from_str(v);
                        }
                        "sleep_timeout_mins" => {
                            if let Ok(val) = v.parse::<u32>() {
                                cfg.sleep_timeout_mins = match val {
                                    1 | 5 | 10 | 30 => val,
                                    _ => 0,
                                };
                            }
                        }
                        "theme" => cfg.theme = ColorTheme::from_str(v),
                        "tile_0" => cfg.tiles[0] = TileFunction::from_str(v),
                        "tile_1" => cfg.tiles[1] = TileFunction::from_str(v),
                        "tile_2" => cfg.tiles[2] = TileFunction::from_str(v),
                        "tile_3" => cfg.tiles[3] = TileFunction::from_str(v),
                        "tile_4" => cfg.tiles[4] = TileFunction::from_str(v),
                        "tile_5" => cfg.tiles[5] = TileFunction::from_str(v),
                        _ => {}
                    }
                }
            }
        }
        cfg.vibration_strength = cfg.effective_vibration();
        cfg
    }

    fn save(&self) {
        let path = get_config_path();
        let content = format!(
            "vibration_enabled={}\nvibration_strength={}\ninitial_screen={}\nsleep_timeout_mins={}\ntheme={}\ntile_0={}\ntile_1={}\ntile_2={}\ntile_3={}\ntile_4={}\ntile_5={}\n",
            self.vibration_enabled,
            self.effective_vibration(),
            self.initial_screen.to_str(),
            self.sleep_timeout_mins,
            self.theme.to_str(),
            self.tiles[0].to_str(),
            self.tiles[1].to_str(),
            self.tiles[2].to_str(),
            self.tiles[3].to_str(),
            self.tiles[4].to_str(),
            self.tiles[5].to_str(),
        );
        let _ = fs::write(path, content);
    }
}

// =========================================================================
// 5-LINE BOLD BLOCK ASCII DIGITS FOR SCREENSAVER (Height: 5, Width: 4)
// =========================================================================
const DIGITS: [[&str; 5]; 10] = [
    ["████", "█  █", "█  █", "█  █", "████"], // 0
    ["  ██", "  ██", "  ██", "  ██", "  ██"], // 1
    ["████", "   █", "████", "█   ", "████"], // 2
    ["████", "   █", "████", "   █", "████"], // 3
    ["█  █", "█  █", "████", "   █", "   █"], // 4
    ["████", "█   ", "████", "   █", "████"], // 5
    ["████", "█   ", "████", "█  █", "████"], // 6
    ["████", "   █", "   █", "   █", "   █"], // 7
    ["████", "█  █", "████", "█  █", "████"], // 8
    ["████", "█  █", "████", "   █", "████"], // 9
];

const COLON: [&str; 5] = [
    "  ",
    "██",
    "  ",
    "██",
    "  ",
];

const SPACE: [&str; 5] = [
    "  ",
    "  ",
    "  ",
    "  ",
    "  ",
];

fn render_big_time(time_str: &str) -> (Vec<String>, usize) {
    let mut lines = vec![String::new(), String::new(), String::new(), String::new(), String::new()];
    let mut width = 0;

    for (i, ch) in time_str.chars().enumerate() {
        if i > 0 {
            for row in 0..5 {
                lines[row].push(' ');
            }
            width += 1;
        }
        match ch {
            '0'..='9' => {
                let idx = ch.to_digit(10).unwrap() as usize;
                for row in 0..5 {
                    lines[row].push_str(DIGITS[idx][row]);
                }
                width += 4;
            }
            ':' => {
                for row in 0..5 {
                    lines[row].push_str(COLON[row]);
                }
                width += 2;
            }
            _ => {
                for row in 0..5 {
                    lines[row].push_str(SPACE[row]);
                }
                width += 2;
            }
        }
    }
    (lines, width)
}

// =========================================================================
// HAPTICS & VIBRATOR (Qualcomm PMIC Force Feedback)
// =========================================================================
const EVIOCSFF: libc::c_int = 0x40304580u32 as i32;

#[repr(C)]
#[derive(Default)]
struct ff_replay {
    length: u16,
    delay: u16,
}

#[repr(C)]
#[derive(Default)]
struct ff_rumble_effect {
    strong_magnitude: u16,
    weak_magnitude: u16,
}

#[repr(C)]
#[derive(Default)]
struct ff_trigger {
    button: u16,
    interval: u16,
}

#[repr(C)]
struct ff_effect {
    type_: u16,
    id: i16,
    direction: u16,
    trigger: ff_trigger,
    replay: ff_replay,
    u: [u64; 4],
}

struct Vibrator {
    fd: Option<libc::c_int>,
    effect_id: i16,
}

impl Vibrator {
    fn new() -> Self {
        let mut chosen = None;
        if let Ok(entries) = fs::read_dir("/dev/input") {
            for entry in entries.flatten() {
                let path = entry.path();
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                if name.starts_with("event") {
                    let sysfs_name = PathBuf::from("/sys/class/input")
                        .join(&*name)
                        .join("device/name");
                    if let Ok(content) = fs::read_to_string(sysfs_name) {
                        if content.to_lowercase().contains("vib") {
                            chosen = Some(path);
                            break;
                        }
                    }
                }
            }
        }

        let path = chosen.unwrap_or_else(|| PathBuf::from("/dev/input/event4"));
        let file = fs::OpenOptions::new().read(true).write(true).open(&path).ok();

        let mut vib = Self {
            fd: file.map(|f| {
                let raw = f.as_raw_fd();
                std::mem::forget(f);
                raw
            }),
            effect_id: -1,
        };

        if let Some(fd) = vib.fd {
            let mut effect = ff_effect {
                type_: 0x50, // FF_RUMBLE
                id: -1,
                direction: 0,
                trigger: ff_trigger::default(),
                replay: ff_replay {
                    length: 100,
                    delay: 0,
                },
                u: [0; 4],
            };
            let rumble = ff_rumble_effect {
                strong_magnitude: 0xFFFF,
                weak_magnitude: 0xFFFF,
            };
            unsafe {
                std::ptr::copy_nonoverlapping(
                    &rumble as *const _ as *const u8,
                    effect.u.as_mut_ptr() as *mut u8,
                    std::mem::size_of::<ff_rumble_effect>(),
                );
                if libc::ioctl(fd, EVIOCSFF, &mut effect) == 0 {
                    vib.effect_id = effect.id;
                }
            }
        }

        vib
    }

    fn pulse(&mut self, duration_ms: u16, strength_pct: u8) {
        let fd = match self.fd {
            Some(fd) if self.effect_id >= 0 => fd,
            _ => return,
        };

        let mag = ((strength_pct.clamp(1, 100) as u32 * 0xFFFF) / 100) as u16;

        let mut effect = ff_effect {
            type_: 0x50,
            id: self.effect_id,
            direction: 0,
            trigger: ff_trigger::default(),
            replay: ff_replay {
                length: duration_ms,
                delay: 0,
            },
            u: [0; 4],
        };
        let rumble = ff_rumble_effect {
            strong_magnitude: mag,
            weak_magnitude: mag,
        };
        unsafe {
            std::ptr::copy_nonoverlapping(
                &rumble as *const _ as *const u8,
                effect.u.as_mut_ptr() as *mut u8,
                std::mem::size_of::<ff_rumble_effect>(),
            );
            libc::ioctl(fd, EVIOCSFF, &mut effect);

            let play = libc::input_event {
                time: libc::timeval { tv_sec: 0, tv_usec: 0 },
                type_: 0x15, // EV_FF
                code: self.effect_id as u16,
                value: 1,
            };
            libc::write(
                fd,
                &play as *const _ as *const libc::c_void,
                std::mem::size_of::<libc::input_event>(),
            );
        }
    }

    fn test_pulse(&mut self, strength_pct: u8) {
        if strength_pct == 0 {
            return;
        }
        // Duration kept at 42ms, magnitude softened to 75%
        self.pulse(42, 75);
    }

    fn pulse_scaled(&mut self, duration_ms: u16, _base_pct: u8, global_strength: u8) {
        if global_strength == 0 {
            return;
        }

        // Calibrated tactile feedback for Redmi 2 ERM motor:
        // Duration kept unchanged (40ms tap, 44ms nav), magnitude softened to 75%
        let dur = if duration_ms <= 26 {
            40 // Standard touchscreen tap feedback
        } else if duration_ms <= 30 {
            44 // Navigation & capacitive buttons
        } else {
            duration_ms.min(55)
        };

        self.pulse(dur, 75);
    }
}

// =========================================================================
// BACKLIGHT MANAGER
// =========================================================================
struct BacklightManager {
    current: u32,
    max: u32,
    path: PathBuf,
    has_write_permission: bool,
}

impl BacklightManager {
    fn new() -> Option<Self> {
        let base = Path::new("/sys/class/backlight");
        let mut chosen = None;
        if let Ok(entries) = fs::read_dir(base) {
            for entry in entries.flatten() {
                chosen = Some(entry.path());
                break;
            }
        }
        let dir = chosen.unwrap_or_else(|| base.join("backlight"));
        let max = fs::read_to_string(dir.join("max_brightness"))
            .ok()?
            .trim()
            .parse::<u32>()
            .ok()?;
        let current = fs::read_to_string(dir.join("brightness"))
            .ok()?
            .trim()
            .parse::<u32>()
            .ok()?;

        let has_write_permission = fs::OpenOptions::new()
            .write(true)
            .open(dir.join("brightness"))
            .is_ok();

        Some(Self {
            current,
            max,
            path: dir,
            has_write_permission,
        })
    }

    fn percent(&self) -> u8 {
        if self.max == 0 {
            return 100;
        }
        ((self.current as f32 / self.max as f32) * 100.0).round().clamp(0.0, 100.0) as u8
    }

    fn set_brightness(&mut self, val: u32) {
        let new_val = val.clamp(0, self.max);
        self.current = new_val;
        let _ = fs::write(self.path.join("brightness"), format!("{}\n", new_val));
    }

    fn adjust(&mut self, delta: i32) {
        let step = (self.max as f32 * 0.08).round().max(1.0) as i32;
        let min_val = (self.max as f32 * 0.04).round().max(5.0) as i32;
        let new_val = (self.current as i32 + delta * step).clamp(min_val, self.max as i32) as u32;
        self.set_brightness(new_val);
    }
}

// =========================================================================
// CPU FREQUENCY & CORE OPTIMIZATION (Snapdragon 410 / MSM8916)
// =========================================================================
fn apply_cpu_optimizations() {
    // 1. Configure kernel bootloader parameter maxcpus=2 in /boot/extlinux/extlinux.conf
    // to keep only 2 cores running (cpu0, cpu1) and leave cpu2 and cpu3 completely dormant.
    if let Ok(content) = fs::read_to_string("/boot/extlinux/extlinux.conf") {
        if !content.contains("maxcpus=2") {
            let updated = content.replace("append ", "append maxcpus=2 ");
            if updated != content {
                let _ = fs::write("/boot/extlinux/extlinux.conf", updated);
            }
        }
    }

    // 2. Offline cpu2 and cpu3 if hotplug sysfs is available:
    let _ = fs::write("/sys/devices/system/cpu/cpu2/online", "0\n");
    let _ = fs::write("/sys/devices/system/cpu/cpu3/online", "0\n");
    let _ = fs::write("/sys/devices/system/cpu/cpu2/hotplug/target", "0\n");
    let _ = fs::write("/sys/devices/system/cpu/cpu3/hotplug/target", "0\n");

    // 3. Set CPU affinity to CPU 0 and CPU 1:
    unsafe {
        let mut set: libc::cpu_set_t = std::mem::zeroed();
        libc::CPU_SET(0, &mut set);
        libc::CPU_SET(1, &mut set);
        libc::sched_setaffinity(0, std::mem::size_of::<libc::cpu_set_t>(), &set);
    }

    // 4. Ensure CPU governor is schedutil and capped at 400 MHz in active TUI mode:
    let _ = fs::write("/sys/devices/system/cpu/cpufreq/policy0/scaling_governor", "schedutil\n");
    let _ = fs::write("/sys/devices/system/cpu/cpufreq/policy0/scaling_max_freq", "400000\n");

    // 5. Enable runtime PM autosuspend on I2C buses/devices so QUP clocks gate when idle:
    if let Ok(entries) = fs::read_dir("/sys/bus/i2c/devices") {
        for entry in entries.flatten() {
            let ctrl = entry.path().join("power/control");
            if ctrl.exists() {
                let _ = fs::write(ctrl, "auto\n");
            }
        }
    }
}

static SLEEP_BLOCKED_RFKILL: std::sync::OnceLock<Mutex<Vec<PathBuf>>> = std::sync::OnceLock::new();

fn enter_sleep_power_state() {
    let _ = fs::write("/sys/class/graphics/fb0/blank", "4\n");
    let _ = fs::write("/sys/devices/system/cpu/cpufreq/policy0/scaling_governor", "powersave\n");
    let _ = fs::write("/sys/devices/system/cpu/cpufreq/policy0/scaling_max_freq", "200000\n");

    // Soft-block any currently active rfkill radios (Wi-Fi, Bluetooth) during sleep
    let store = SLEEP_BLOCKED_RFKILL.get_or_init(|| Mutex::new(Vec::new()));
    if let Ok(mut saved) = store.lock() {
        if let Ok(entries) = fs::read_dir("/sys/class/rfkill") {
            for entry in entries.flatten() {
                let soft_path = entry.path().join("soft");
                if let Ok(val) = fs::read_to_string(&soft_path) {
                    if val.trim() == "0" {
                        if fs::write(&soft_path, "1\n").is_ok() && !saved.contains(&soft_path) {
                            saved.push(soft_path);
                        }
                    }
                }
            }
        }
    }
}

fn ensure_display_blanked() {
    let dpms_path = "/sys/class/drm/card0-DSI-1/dpms";
    if let Ok(state) = fs::read_to_string(dpms_path) {
        if state.trim() != "Off" {
            let _ = fs::write("/sys/class/graphics/fb0/blank", "4\n");
        }
    }
}

fn exit_sleep_power_state() {
    let _ = fs::write("/sys/devices/system/cpu/cpufreq/policy0/scaling_governor", "schedutil\n");
    let _ = fs::write("/sys/devices/system/cpu/cpufreq/policy0/scaling_max_freq", "400000\n");
    let _ = fs::write("/sys/class/graphics/fb0/blank", "0\n");

    // Restore rfkill radios that were active prior to sleep
    if let Some(store) = SLEEP_BLOCKED_RFKILL.get() {
        if let Ok(mut saved) = store.lock() {
            for soft_path in saved.drain(..) {
                let _ = fs::write(soft_path, "0\n");
            }
        }
    }
}

fn rebind_touchscreen() {
    let unbind_path = "/sys/bus/i2c/drivers/edt_ft5x06/unbind";
    let bind_path = "/sys/bus/i2c/drivers/edt_ft5x06/bind";
    if Path::new(unbind_path).exists() && Path::new(bind_path).exists() {
        let _ = fs::write(unbind_path, "2-0038\n");
        thread::sleep(Duration::from_millis(150));
        let _ = fs::write(bind_path, "2-0038\n");
        thread::sleep(Duration::from_millis(100));
    }
}

fn enter_kernel_suspend() -> bool {
    // Kernel s2idle on this MSM8916 build cannot be woken by pm8941_pwrkey;
    // stay in optimized userspace/cpuidle sleep (powersave 200MHz + rfkill block + poll(-1)).
    false
}

// =========================================================================
// DISPLAY POWER & SLEEP MANAGER
// =========================================================================
struct DisplayPowerManager {
    saved_brightness: u32,
    is_sleeping: bool,
}

impl DisplayPowerManager {
    fn new(initial_brightness: u32) -> Self {
        Self {
            saved_brightness: initial_brightness.max(25),
            is_sleeping: false,
        }
    }

    fn sleep(&mut self, bl: &mut Option<BacklightManager>) {
        if let Some(ref mut b) = bl {
            if b.current > 0 {
                self.saved_brightness = b.current;
            }
            b.set_brightness(0);
        }
        enter_sleep_power_state();
        self.is_sleeping = true;
    }

    fn wake(&mut self, bl: &mut Option<BacklightManager>) {
        exit_sleep_power_state();
        let target = self.saved_brightness.max(25);
        if let Some(ref mut b) = bl {
            b.set_brightness(target);
        }
        self.is_sleeping = false;
    }
}

// =========================================================================
// HARDWARE INPUT LISTENER (Volume keys + Touchscreen + Capacitive buttons)
// =========================================================================
fn open_input_devices() -> (Vec<fs::File>, Vec<libc::pollfd>) {
    let mut fds = Vec::new();
    if let Ok(entries) = fs::read_dir("/dev/input") {
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with("event") {
                if let Ok(file) = fs::OpenOptions::new().read(true).open(entry.path()) {
                    fds.push(file);
                }
            }
        }
    }
    let poll_fds = fds
        .iter()
        .map(|f| libc::pollfd {
            fd: f.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();
    (fds, poll_fds)
}

fn spawn_input_listener(
    bl: Arc<Mutex<Option<BacklightManager>>>,
    vib: Arc<Mutex<Vibrator>>,
    screen: Arc<RwLock<ScreenState>>,
    wakeup: Arc<(Mutex<bool>, Condvar)>,
    config: Arc<RwLock<AppConfig>>,
    is_sleeping: Arc<AtomicBool>,
    last_activity: Arc<Mutex<std::time::Instant>>,
    calendar: Arc<Mutex<calendar::CalendarState>>,
    timer: Arc<Mutex<timer::TimerState>>,
    settings_scroll: Arc<AtomicUsize>,
) -> bool {
    let (initial_fds, initial_poll_fds) = open_input_devices();

    if initial_fds.is_empty() {
        return false;
    }

    thread::spawn(move || {
        let mut _fds = initial_fds;
        let mut poll_fds_copy = initial_poll_fds;
        let mut cur_x: i32 = -1;
        let mut cur_y: i32 = -1;
        let mut tracking_active = false;
        let mut new_touch_started = false;
        let mut last_touch_action = std::time::Instant::now();
        let mut last_touch_time = std::time::Instant::now();
        let mut last_kernel_wake = std::time::Instant::now() - Duration::from_secs(10);
        let mut last_menu_tap = std::time::Instant::now() - Duration::from_secs(10);
        let mut prev_screen = if let Ok(s) = screen.read() { *s } else { ScreenState::Screensaver };
        let mut nav_history: Vec<ScreenState> = Vec::new();

        enum NavButton {
            Recents,
            Home,
            Back,
        }

        let perform_nav = |btn: NavButton,
                           screen: &Arc<RwLock<ScreenState>>,
                           config: &Arc<RwLock<AppConfig>>,
                           vib: &Arc<Mutex<Vibrator>>,
                           calendar: &Arc<Mutex<calendar::CalendarState>>,
                           prev_screen: &mut ScreenState,
                           nav_history: &mut Vec<ScreenState>,
                           last_menu_tap: &mut std::time::Instant|
         -> bool {
            let cur_scr = if let Ok(s) = screen.read() { *s } else { ScreenState::Screensaver };
            let default_scr = if let Ok(c) = config.read() { c.initial_screen } else { ScreenState::Screensaver };
            let global_v = if let Ok(c) = config.read() { c.vibration_strength } else { 35 };

            if let Ok(mut v) = vib.lock() {
                v.pulse_scaled(30, 35, global_v);
            }

            match btn {
                NavButton::Back => {
                    // Android-style Back: close Calendar sub-view first before popping screen history
                    if cur_scr == ScreenState::Calendar {
                        if let Ok(mut cal) = calendar.lock() {
                            if cal.mode == calendar::CalendarMode::AddEvent {
                                cal.mode = calendar::CalendarMode::MonthAndDay;
                                return true;
                            }
                        }
                    }
                    let next_scr = nav_history.pop().unwrap_or(match cur_scr {
                        ScreenState::Settings | ScreenState::Calendar | ScreenState::Timer => ScreenState::Menu,
                        ScreenState::Menu => ScreenState::Screensaver,
                        ScreenState::Screensaver => ScreenState::Screensaver,
                    });
                    if next_scr != cur_scr {
                        *prev_screen = cur_scr;
                        if let Ok(mut s) = screen.write() {
                            *s = next_scr;
                        }
                        return true;
                    }
                    false
                }
                NavButton::Home => {
                    if let Ok(mut cal) = calendar.lock() {
                        cal.mode = calendar::CalendarMode::MonthAndDay;
                    }
                    if cur_scr != default_scr {
                        *prev_screen = cur_scr;
                        nav_history.clear();
                        if let Ok(mut s) = screen.write() {
                            *s = default_scr;
                        }
                        return true;
                    }
                    false
                }
                NavButton::Recents => {
                    let now_tap = std::time::Instant::now();
                    let is_double_tap = now_tap.duration_since(*last_menu_tap) <= Duration::from_millis(450);
                    let next_scr = if is_double_tap {
                        *last_menu_tap = now_tap - Duration::from_secs(10);
                        if *prev_screen != cur_scr {
                            *prev_screen
                        } else {
                            match cur_scr {
                                ScreenState::Screensaver => ScreenState::Menu,
                                ScreenState::Menu => ScreenState::Screensaver,
                                ScreenState::Settings | ScreenState::Calendar | ScreenState::Timer => ScreenState::Menu,
                            }
                        }
                    } else {
                        *last_menu_tap = now_tap;
                        if cur_scr != ScreenState::Menu {
                            ScreenState::Menu
                        } else if *prev_screen != ScreenState::Menu {
                            *prev_screen
                        } else {
                            ScreenState::Screensaver
                        }
                    };
                    if next_scr != cur_scr {
                        if nav_history.last().copied() != Some(cur_scr) {
                            nav_history.push(cur_scr);
                            if nav_history.len() > 16 {
                                nav_history.remove(0);
                            }
                        }
                        *prev_screen = cur_scr;
                        if let Ok(mut s) = screen.write() {
                            *s = next_scr;
                        }
                        return true;
                    }
                    false
                }
            }
        };

        let mut display_power = DisplayPowerManager::new(
            if let Ok(lock) = bl.lock() {
                if let Some(ref b) = *lock { b.current } else { 30 }
            } else { 30 }
        );

        loop {
            let poll_timeout_ms = if is_sleeping.load(Ordering::SeqCst) {
                -1
            } else if tracking_active {
                50
            } else {
                5000
            };
            let ret = unsafe {
                libc::poll(
                    poll_fds_copy.as_mut_ptr(),
                    poll_fds_copy.len() as libc::nfds_t,
                    poll_timeout_ms,
                )
            };

            let now = std::time::Instant::now();

            // Inactivity auto-sleep check:
            if !is_sleeping.load(Ordering::SeqCst) {
                let timeout_mins = if let Ok(c) = config.read() {
                    c.sleep_timeout_mins
                } else {
                    5
                };
                if timeout_mins > 0 {
                    let last = if let Ok(l) = last_activity.lock() { *l } else { now };
                    if now.duration_since(last).as_secs() >= timeout_mins as u64 * 60 {
                        if let Ok(mut lock) = bl.lock() {
                            display_power.sleep(&mut *lock);
                        }
                        is_sleeping.store(true, Ordering::SeqCst);
                        let (lock, cvar) = &*wakeup;
                        if let Ok(_flag) = lock.lock() {
                            cvar.notify_all();
                        }
                        if enter_kernel_suspend() {
                            last_kernel_wake = std::time::Instant::now();
                            rebind_touchscreen();
                            let (new_fds, new_poll_fds) = open_input_devices();
                            if !new_fds.is_empty() {
                                _fds = new_fds;
                                poll_fds_copy = new_poll_fds;
                            }
                            if let Ok(mut lock) = bl.lock() {
                                display_power.wake(&mut *lock);
                            }
                            is_sleeping.store(false, Ordering::SeqCst);
                            if let Ok(mut l) = last_activity.lock() {
                                *l = std::time::Instant::now();
                            }
                            let (lock, cvar) = &*wakeup;
                            if let Ok(mut flag) = lock.lock() {
                                *flag = true;
                                cvar.notify_all();
                            }
                            continue;
                        }
                    }
                }
            }

            if ret == 0 {
                // Safety watchdog: reset touch tracking state if no events for 200ms
                if tracking_active && now.duration_since(last_touch_time).as_millis() >= 200 {
                    tracking_active = false;
                    new_touch_started = false;
                    cur_x = -1;
                    cur_y = -1;
                }
            } else if ret > 0 {
                let mut changed = false;
                let mut need_reopen = false;
                'pfd_loop: for pfd in &poll_fds_copy {
                    if (pfd.revents & libc::POLLIN) != 0 {
                        let mut ev_buf: [libc::input_event; 32] = unsafe { std::mem::zeroed() };
                        let bytes = unsafe {
                            libc::read(
                                pfd.fd,
                                ev_buf.as_mut_ptr() as *mut libc::c_void,
                                std::mem::size_of_val(&ev_buf),
                            )
                        };
                        if bytes > 0 {
                            let count = bytes as usize / std::mem::size_of::<libc::input_event>();
                            for ev in &ev_buf[..count] {
                                // 0. Check for Power key (KEY_POWER = 116)
                                if ev.type_ == 1 && ev.code == 116 && ev.value == 1 {
                                    if std::time::Instant::now().duration_since(last_kernel_wake) < Duration::from_millis(500) {
                                        continue;
                                    }
                                    let now_sleeping = !is_sleeping.load(Ordering::SeqCst);
                                    let global_v = if let Ok(c) = config.read() { c.vibration_strength } else { 35 };

                                    if now_sleeping {
                                        // Enter sleep
                                        if let Ok(mut v) = vib.lock() {
                                            v.pulse_scaled(26, 30, global_v);
                                        }
                                        thread::sleep(Duration::from_millis(35));
                                        if let Ok(mut lock) = bl.lock() {
                                            display_power.sleep(&mut *lock);
                                        }
                                        is_sleeping.store(true, Ordering::SeqCst);
                                        let (lock, cvar) = &*wakeup;
                                        if let Ok(_flag) = lock.lock() {
                                            cvar.notify_all();
                                        }
                                        if enter_kernel_suspend() {
                                            last_kernel_wake = std::time::Instant::now();
                                            rebind_touchscreen();
                                            need_reopen = true;
                                            if let Ok(mut lock) = bl.lock() {
                                                display_power.wake(&mut *lock);
                                            }
                                            is_sleeping.store(false, Ordering::SeqCst);
                                            if let Ok(mut l) = last_activity.lock() {
                                                *l = std::time::Instant::now();
                                            }
                                            if let Ok(mut v) = vib.lock() {
                                                v.pulse_scaled(30, 35, global_v);
                                            }
                                            let (lock, cvar) = &*wakeup;
                                            if let Ok(mut flag) = lock.lock() {
                                                *flag = true;
                                                cvar.notify_all();
                                            }
                                            break 'pfd_loop;
                                        }
                                    } else {
                                        // Wake up
                                        if let Ok(mut lock) = bl.lock() {
                                            display_power.wake(&mut *lock);
                                        }
                                        is_sleeping.store(false, Ordering::SeqCst);
                                        if let Ok(mut l) = last_activity.lock() {
                                            *l = std::time::Instant::now();
                                        }
                                        if let Ok(mut v) = vib.lock() {
                                            v.pulse_scaled(30, 35, global_v);
                                        }
                                        let (lock, cvar) = &*wakeup;
                                        if let Ok(mut flag) = lock.lock() {
                                            *flag = true;
                                            cvar.notify_all();
                                        }
                                    }
                                    continue;
                                }

                                // If sleeping: ignore all other touch and button inputs!
                                if is_sleeping.load(Ordering::SeqCst) {
                                    continue;
                                }

                                if let Ok(mut l) = last_activity.lock() {
                                    *l = now;
                                }

                                // 1. Absolute touch coordinates tracking
                                if ev.type_ == 3 {
                                    // EV_ABS
                                    last_touch_time = now;
                                    if ev.code == 0x35 {
                                        // ABS_MT_POSITION_X: only update on positive coordinate
                                        if ev.value > 0 {
                                            cur_x = ev.value;
                                            if !tracking_active {
                                                tracking_active = true;
                                                new_touch_started = true;
                                            }
                                        }
                                    } else if ev.code == 0x36 {
                                        // ABS_MT_POSITION_Y: only update on positive coordinate
                                        if ev.value > 0 {
                                            cur_y = ev.value;
                                            if !tracking_active {
                                                tracking_active = true;
                                                new_touch_started = true;
                                            }
                                        }
                                    } else if ev.code == 0x39 {
                                        // ABS_MT_TRACKING_ID
                                        if ev.value >= 0 {
                                            tracking_active = true;
                                            new_touch_started = true;
                                        } else {
                                            // ev.value == -1: finger released
                                            tracking_active = false;
                                            new_touch_started = false;
                                            cur_x = -1;
                                            cur_y = -1;
                                        }
                                    }
                                }
                                // 2. Hardware keys and touch events
                                else if ev.type_ == 1 {
                                    // Volume buttons
                                    if ev.value == 1 || ev.value == 2 {
                                        let cur_scr = if let Ok(s) = screen.read() { *s } else { ScreenState::Screensaver };
                                        if cur_scr == ScreenState::Settings {
                                            // In Settings screen: volume buttons scroll the screen
                                            let global_v = if let Ok(c) = config.read() { c.vibration_strength } else { 35 };
                                            let max_scroll = settings_max_scroll(get_term_size().1);
                                            if ev.code == 115 {
                                                // Vol+: Scroll Up
                                                let cur_s = settings_scroll.load(Ordering::SeqCst);
                                                let next_s = cur_s.saturating_sub(3);
                                                if next_s != cur_s {
                                                    settings_scroll.store(next_s, Ordering::SeqCst);
                                                    changed = true;
                                                }
                                                if let Ok(mut v) = vib.lock() {
                                                    v.pulse_scaled(14, 30, global_v);
                                                }
                                            } else if ev.code == 114 {
                                                // Vol-: Scroll Down
                                                let cur_s = settings_scroll.load(Ordering::SeqCst);
                                                let next_s = (cur_s + 3).min(max_scroll);
                                                if next_s != cur_s {
                                                    settings_scroll.store(next_s, Ordering::SeqCst);
                                                    changed = true;
                                                }
                                                if let Ok(mut v) = vib.lock() {
                                                    v.pulse_scaled(14, 30, global_v);
                                                }
                                            }
                                        } else {
                                            // In Screensaver or Menu: volume buttons adjust backlight brightness
                                            let global_v = if let Ok(c) = config.read() { c.vibration_strength } else { 35 };
                                            if ev.code == 115 {
                                                if let Ok(mut lock) = bl.lock() {
                                                    if let Some(ref mut b) = *lock {
                                                        b.adjust(1);
                                                        changed = true;
                                                    }
                                                }
                                                if let Ok(mut v) = vib.lock() {
                                                    v.pulse_scaled(26, 30, global_v);
                                                }
                                            } else if ev.code == 114 {
                                                if let Ok(mut lock) = bl.lock() {
                                                    if let Some(ref mut b) = *lock {
                                                        b.adjust(-1);
                                                        changed = true;
                                                    }
                                                }
                                                if let Ok(mut v) = vib.lock() {
                                                    v.pulse_scaled(26, 30, global_v);
                                                }
                                            }
                                        }
                                    }
                                    // Discrete KEY_MENU (139) / KEY_APPSELECT (580) -> Android Recents switch
                                    else if ev.code == 139 || ev.code == 580 || ev.code == 217 {
                                        if perform_nav(NavButton::Recents, &screen, &config, &vib, &calendar, &mut prev_screen, &mut nav_history, &mut last_menu_tap) {
                                            changed = true;
                                        }
                                    }
                                    // Discrete KEY_HOMEPAGE (172) -> Android Home
                                    else if ev.code == 172 {
                                        if perform_nav(NavButton::Home, &screen, &config, &vib, &calendar, &mut prev_screen, &mut nav_history, &mut last_menu_tap) {
                                            changed = true;
                                        }
                                    }
                                    // Discrete KEY_BACK (158) -> Android Back
                                    else if ev.code == 158 {
                                        if perform_nav(NavButton::Back, &screen, &config, &vib, &calendar, &mut prev_screen, &mut nav_history, &mut last_menu_tap) {
                                            changed = true;
                                        }
                                    }

                                    // BTN_TOUCH: 1 = touch down, 0 = touch up
                                    if ev.code == 330 {
                                        if ev.value == 1 {
                                            if !tracking_active {
                                                tracking_active = true;
                                                new_touch_started = true;
                                            }
                                        } else if ev.value == 0 {
                                            tracking_active = false;
                                            new_touch_started = false;
                                            cur_x = -1;
                                            cur_y = -1;
                                        }
                                    }
                                }
                                // 3. SYN_REPORT: Entire touch frame packet is ready
                                else if ev.type_ == 0 && ev.code == 0 {
                                    if new_touch_started && cur_x > 0 && cur_y > 0 {
                                        new_touch_started = false;

                                        if now.duration_since(last_touch_action).as_millis() >= 80 {
                                            last_touch_action = now;

                                            let cur_scr = if let Ok(s) = screen.read() {
                                                *s
                                            } else {
                                                ScreenState::Screensaver
                                            };

                                            let global_v = if let Ok(c) = config.read() { c.vibration_strength } else { 35 };

                                            // Redmi 2 Bottom Capacitive Buttons area (Y >= 1300, hardware sends Y = 1344)
                                            if cur_y >= 1300 {
                                                let btn = if cur_x < 260 {
                                                    NavButton::Recents
                                                } else if cur_x <= 460 {
                                                    NavButton::Home
                                                } else {
                                                    NavButton::Back
                                                };
                                                if perform_nav(btn, &screen, &config, &vib, &calendar, &mut prev_screen, &mut nav_history, &mut last_menu_tap) {
                                                    changed = true;
                                                }
                                            }
                                            // Active Screen area (0 <= Y <= 1280)
                                            else if cur_y <= 1280 {
                                                if cur_scr == ScreenState::Screensaver {
                                                    // Tapping anywhere on screensaver opens Menu with tactile feedback
                                                    nav_history.push(ScreenState::Screensaver);
                                                    prev_screen = ScreenState::Screensaver;
                                                    if let Ok(mut s) = screen.write() {
                                                        *s = ScreenState::Menu;
                                                    }
                                                    if let Ok(mut v) = vib.lock() {
                                                        v.pulse_scaled(26, 30, global_v);
                                                    }
                                                    changed = true;
                                                } else if cur_scr == ScreenState::Menu {
                                                    // Menu screen tile taps (36px row height, 8-line cards)
                                                    let tile_idx = if cur_y <= 450 {
                                                        if cur_x <= 360 { 0 } else { 1 }
                                                    } else if cur_y <= 774 {
                                                        if cur_x <= 360 { 2 } else { 3 }
                                                    } else {
                                                        if cur_x <= 360 { 4 } else { 5 }
                                                    };
                                                    let tile_func = if let Ok(c) = config.read() {
                                                        c.tiles[tile_idx]
                                                    } else {
                                                        TileFunction::Empty
                                                    };

                                                    match tile_func {
                                                        TileFunction::Screensaver => {
                                                            nav_history.push(ScreenState::Menu);
                                                            prev_screen = ScreenState::Menu;
                                                            if let Ok(mut s) = screen.write() {
                                                                *s = ScreenState::Screensaver;
                                                            }
                                                            changed = true;
                                                        }
                                                        TileFunction::Settings => {
                                                            settings_scroll.store(0, Ordering::SeqCst);
                                                            nav_history.push(ScreenState::Menu);
                                                            prev_screen = ScreenState::Menu;
                                                            if let Ok(mut s) = screen.write() {
                                                                *s = ScreenState::Settings;
                                                            }
                                                            changed = true;
                                                        }
                                                        TileFunction::Calendar => {
                                                            nav_history.push(ScreenState::Menu);
                                                            prev_screen = ScreenState::Menu;
                                                            if let Ok(mut s) = screen.write() {
                                                                *s = ScreenState::Calendar;
                                                            }
                                                            changed = true;
                                                        }
                                                        TileFunction::Timer => {
                                                            nav_history.push(ScreenState::Menu);
                                                            prev_screen = ScreenState::Menu;
                                                            if let Ok(mut s) = screen.write() {
                                                                *s = ScreenState::Timer;
                                                            }
                                                            changed = true;
                                                        }
                                                        TileFunction::Empty => {}
                                                    }
                                                    if let Ok(mut v) = vib.lock() {
                                                        v.pulse_scaled(26, 30, global_v);
                                                    }
                                                } else if cur_scr == ScreenState::Settings && cur_y >= 180 && cur_y < 1224 {
                                                    // Settings screen interaction (scroll-adjusted against content_lines starting at y=180, 36px/row)
                                                    let cur_scroll = settings_scroll.load(Ordering::SeqCst) as i32;
                                                    let sy = (cur_y - 180) + cur_scroll * 36;
                                                    if sy >= 20 && sy <= 190 {
                                                        // 1. Vibration control: Toggle ON/OFF
                                                        let was_or_is_enabled = if let Ok(mut c) = config.write() {
                                                            let prev = c.vibration_enabled;
                                                            if cur_x < 360 {
                                                                c.vibration_enabled = true;
                                                            } else {
                                                                c.vibration_enabled = false;
                                                            }
                                                            c.vibration_strength = c.effective_vibration();
                                                            c.save();
                                                            prev || c.vibration_enabled
                                                        } else {
                                                            true
                                                        };
                                                        if was_or_is_enabled {
                                                            if let Ok(mut v) = vib.lock() {
                                                                v.test_pulse(100);
                                                            }
                                                        }
                                                        changed = true;
                                                    } else if sy > 190 && sy <= 370 {
                                                        // 2. Initial Screen: [ ◀ ] [ ● <Screen> ] [ ▶ ]
                                                        if let Ok(mut c) = config.write() {
                                                            let delta = if cur_x < 220 { -1 } else { 1 };
                                                            c.initial_screen = c.initial_screen.cycle(delta);
                                                            c.save();
                                                        }
                                                        if let Ok(mut v) = vib.lock() {
                                                            v.pulse_scaled(26, 30, global_v);
                                                        }
                                                        changed = true;
                                                    } else if sy > 370 && sy <= 555 {
                                                        // 3. Sleep Timeout: [ 1м ] [ 5м ] [ 10м ] [ 30м ] [ Выкл ]
                                                        if let Ok(mut c) = config.write() {
                                                            if cur_x < 135 {
                                                                c.sleep_timeout_mins = 1;
                                                            } else if cur_x < 260 {
                                                                c.sleep_timeout_mins = 5;
                                                            } else if cur_x < 385 {
                                                                c.sleep_timeout_mins = 10;
                                                            } else if cur_x < 515 {
                                                                c.sleep_timeout_mins = 30;
                                                            } else {
                                                                c.sleep_timeout_mins = 0;
                                                            }
                                                            c.save();
                                                        }
                                                        if let Ok(mut v) = vib.lock() {
                                                            v.pulse_scaled(26, 30, global_v);
                                                        }
                                                        changed = true;
                                                    } else if sy > 555 && sy <= 950 {
                                                        // 4. Tile mapping (2x3 grid: lines 17..19, 20..22, 23..25 -> y 612..720, 720..828, 828..936)
                                                        let slot_idx = if sy <= 720 {
                                                            if cur_x < 360 { 0 } else { 1 }
                                                        } else if sy <= 828 {
                                                            if cur_x < 360 { 2 } else { 3 }
                                                        } else {
                                                            if cur_x < 360 { 4 } else { 5 }
                                                        };
                                                        if let Ok(mut c) = config.write() {
                                                            c.tiles[slot_idx] = c.tiles[slot_idx].next();
                                                            c.save();
                                                        }
                                                        if let Ok(mut v) = vib.lock() {
                                                            v.pulse_scaled(26, 30, global_v);
                                                        }
                                                        changed = true;
                                                    } else if sy > 950 && sy <= 1130 {
                                                        // 5. Theme: [ ◀ ] [ ● <Theme> ] [ ▶ ]
                                                        let new_theme = if let Ok(mut c) = config.write() {
                                                            let delta = if cur_x < 220 { -1 } else { 1 };
                                                            c.theme = c.theme.cycle(delta);
                                                            c.save();
                                                            Some(c.theme)
                                                        } else {
                                                            None
                                                        };
                                                        if let Some(t) = new_theme {
                                                            t.apply_to_vt();
                                                        }
                                                        if let Ok(mut v) = vib.lock() {
                                                            v.pulse_scaled(26, 30, global_v);
                                                        }
                                                        changed = true;
                                                    }
                                                } else if cur_scr == ScreenState::Calendar {
                                                    let outcome = if let Ok(mut cal) = calendar.lock() {
                                                        calendar::handle_calendar_touch(cur_x, cur_y, &mut cal)
                                                    } else {
                                                        calendar::CalendarTouchOutcome::Stay
                                                    };
                                                    match outcome {
                                                        calendar::CalendarTouchOutcome::Changed => {
                                                            if let Ok(mut v) = vib.lock() {
                                                                v.pulse_scaled(26, 30, global_v);
                                                            }
                                                            changed = true;
                                                        }
                                                        calendar::CalendarTouchOutcome::Stay => {}
                                                    }
                                                } else if cur_scr == ScreenState::Timer {
                                                    let outcome = match (timer.lock(), calendar.lock()) {
                                                        (Ok(mut t), Ok(mut cal)) => {
                                                            timer::handle_timer_touch(cur_x, cur_y, &mut t, &mut cal)
                                                        }
                                                        _ => timer::TimerTouchOutcome::Stay,
                                                    };
                                                    match outcome {
                                                        timer::TimerTouchOutcome::Changed => {
                                                            if let Ok(mut v) = vib.lock() {
                                                                v.pulse_scaled(26, 30, global_v);
                                                            }
                                                            changed = true;
                                                        }
                                                        timer::TimerTouchOutcome::Stay => {}
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if need_reopen {
                    let (new_fds, new_poll_fds) = open_input_devices();
                    if !new_fds.is_empty() {
                        _fds = new_fds;
                        poll_fds_copy = new_poll_fds;
                    }
                }
                if changed {
                    let (lock, cvar) = &*wakeup;
                    if let Ok(mut flag) = lock.lock() {
                        *flag = true;
                        cvar.notify_one();
                    }
                }
            }
        }
    });

    true
}

// =========================================================================
// BATTERY TELEMETRY & SMOOTHING
// =========================================================================
#[derive(Clone)]
pub(crate) struct BatteryInfo {
    pub(crate) capacity: u8,
    pub(crate) status: String,
    pub(crate) temp_c: Option<f32>,
    pub(crate) voltage_v: Option<f32>,
    pub(crate) current_now_ua: Option<f32>,
    pub(crate) charge_full_design_uah: f32,
    pub(crate) is_charging: bool,
}

fn resolve_battery_path() -> PathBuf {
    let base_path = Path::new("/sys/class/power_supply");
    if let Ok(entries) = fs::read_dir(base_path) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if name.contains("battery") || name.starts_with("BAT") {
                return path;
            }
        }
    }
    base_path.join("smb1360-battery")
}

fn check_is_charging(bat_dir: &Path) -> bool {
    if let Ok(status) = fs::read_to_string(bat_dir.join("status")) {
        let s = status.trim().to_lowercase();
        if s == "charging" {
            return true;
        }
        if s == "discharging" || s == "not charging" {
            return false;
        }
    }

    if let Ok(cable_state) = fs::read_to_string("/sys/class/extcon/extcon0/cable.0/state") {
        if cable_state.trim() == "1" {
            return true;
        }
    }

    false
}

fn read_battery_info(dir: &Path) -> BatteryInfo {
    let capacity = fs::read_to_string(dir.join("capacity"))
        .ok()
        .and_then(|s| s.trim().parse::<u8>().ok())
        .unwrap_or(0);

    let status = fs::read_to_string(dir.join("status"))
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "Unknown".to_string());

    let temp_c = fs::read_to_string(dir.join("temp"))
        .ok()
        .and_then(|s| s.trim().parse::<f32>().ok())
        .map(|t| t / 10.0);

    let voltage_v = fs::read_to_string(dir.join("voltage_now"))
        .ok()
        .and_then(|s| s.trim().parse::<f32>().ok())
        .map(|v| v / 1_000_000.0);

    let current_now_ua = fs::read_to_string(dir.join("current_now"))
        .ok()
        .and_then(|s| s.trim().parse::<f32>().ok());

    let charge_full_design_uah = fs::read_to_string(dir.join("charge_full_design"))
        .or_else(|_| fs::read_to_string(dir.join("charge_full")))
        .ok()
        .and_then(|s| s.trim().parse::<f32>().ok())
        .unwrap_or(2_200_000.0);

    let is_charging = check_is_charging(dir);

    BatteryInfo {
        capacity,
        status,
        temp_c,
        voltage_v,
        current_now_ua,
        charge_full_design_uah,
        is_charging,
    }
}

struct CurrentSmoother {
    smoothed: f32,
    initialized: bool,
}

impl CurrentSmoother {
    fn new() -> Self {
        Self {
            smoothed: 0.0,
            initialized: false,
        }
    }

    fn update(&mut self, raw_current_ua: f32) -> f32 {
        let abs_current = raw_current_ua.abs();
        if !self.initialized {
            if abs_current > 1000.0 {
                self.smoothed = abs_current;
                self.initialized = true;
            }
        } else if abs_current > 1000.0 {
            self.smoothed = 0.1 * abs_current + 0.9 * self.smoothed;
        }
        self.smoothed
    }
}

fn estimate_time_string(bat: &BatteryInfo, smoothed_current_ua: f32) -> String {
    let s = bat.status.trim().to_lowercase();

    if !bat.is_charging {
        let current_ua = if smoothed_current_ua > 10_000.0 {
            smoothed_current_ua
        } else {
            180_000.0
        };
        let left_uah = (bat.capacity as f32) * (bat.charge_full_design_uah / 100.0);
        let hours = left_uah / current_ua;
        format!("\x1b[1;33m⏱ До разрядки: {}\x1b[0m", format_hours(hours))
    } else {
        if s == "full" || bat.capacity >= 100 {
            "\x1b[1;32m✓ Заряжен (работает от сети)\x1b[0m".to_string()
        } else {
            let current_ua = if smoothed_current_ua > 10_000.0 {
                smoothed_current_ua
            } else {
                300_000.0
            };
            let remaining_uah = (100.0 - bat.capacity as f32).max(0.0) * (bat.charge_full_design_uah / 100.0);
            let hours = remaining_uah / current_ua;
            format!("\x1b[1;32m⚡ До полной зарядки: {}\x1b[0m", format_hours(hours))
        }
    }
}

pub(crate) fn estimate_compact_time_string(bat: &BatteryInfo, smoothed_current_ua: f32) -> String {
    let s = bat.status.trim().to_lowercase();
    if !bat.is_charging {
        let current_ua = if smoothed_current_ua > 10_000.0 {
            smoothed_current_ua
        } else {
            180_000.0
        };
        let left_uah = (bat.capacity as f32) * (bat.charge_full_design_uah / 100.0);
        let hours = left_uah / current_ua;
        format!("⏱ {}", format_hours(hours))
    } else {
        if s == "full" || bat.capacity >= 100 {
            "✓ Полный".to_string()
        } else {
            let current_ua = if smoothed_current_ua > 10_000.0 {
                smoothed_current_ua
            } else {
                300_000.0
            };
            let remaining_uah = (100.0 - bat.capacity as f32).max(0.0) * (bat.charge_full_design_uah / 100.0);
            let hours = remaining_uah / current_ua;
            format!("⚡ {}", format_hours(hours))
        }
    }
}

fn format_hours(hours: f32) -> String {
    if hours.is_nan() || hours.is_infinite() || hours <= 0.0 {
        return "расчет...".to_string();
    }
    let total_mins = (hours * 60.0).round() as u32;
    if total_mins > 60 * 99 {
        return "> 99 ч".to_string();
    }
    let h = total_mins / 60;
    let m = total_mins % 60;
    if h > 0 {
        format!("~{}ч {:02}м", h, m)
    } else {
        format!("~{}м", m)
    }
}

fn render_progress_bar(pct: u8, width: usize) -> String {
    let filled = ((pct as usize * width) + 50) / 100;
    let mut bar = String::with_capacity(width * 4);
    for i in 0..width {
        if i < filled {
            bar.push('█');
        } else {
            bar.push('░');
        }
    }
    bar
}

// =========================================================================
// RAW TERMINAL SETUP
// =========================================================================
struct RawTerminal;

impl RawTerminal {
    fn enter() -> Self {
        let _ = std::process::Command::new("/usr/sbin/setfont")
            .args(["-C", "/dev/tty1", "zed-mono-36m-icons"])
            .status();
        unsafe {
            let mut termios: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(libc::STDIN_FILENO, &mut termios) == 0 {
                let mut raw = termios;
                libc::cfmakeraw(&mut raw);
                raw.c_oflag |= libc::OPOST;
                libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &raw);
            }
        }
        // Apply Gruvbox Dark 16-color palette on Linux VT
        print!(
            "\x1b]P0282828\
             \x1b]P1cc241d\
             \x1b]P298971a\
             \x1b]P3d79921\
             \x1b]P4458588\
             \x1b]P5b16286\
             \x1b]P6689d6a\
             \x1b]P7a89984\
             \x1b]P8928374\
             \x1b]P9fb4934\
             \x1b]PAb8bb26\
             \x1b]PBfabd2f\
             \x1b]PC83a598\
             \x1b]PDd3869b\
             \x1b]PE8ec07c\
             \x1b]PFebdbb2"
        );
        print!("\x1b[?1049h\x1b[?25l\x1b[2J\x1b[H");
        stdout().flush().ok();
        RawTerminal
    }
}

impl Drop for RawTerminal {
    fn drop(&mut self) {
        exit_sleep_power_state();
        let _ = fs::write("/sys/devices/system/cpu/cpufreq/policy0/scaling_max_freq", "998400\n");
        print!("\x1b]R\x1b[?25h\x1b[?1049l\x1b[0m\r\n");
        stdout().flush().ok();
        unsafe {
            let mut termios: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(libc::STDIN_FILENO, &mut termios) == 0 {
                termios.c_lflag |= libc::ICANON | libc::ECHO | libc::ISIG;
                libc::tcsetattr(libc::STDIN_FILENO, libc::TCSANOW, &termios);
            }
        }
    }
}

enum StdinAction {
    Continue,
    Redraw,
    Exit,
}

fn check_stdin_keys(
    screen: &Arc<RwLock<ScreenState>>,
    vib: &Arc<Mutex<Vibrator>>,
    wakeup: &Arc<(Mutex<bool>, Condvar)>,
    config: &Arc<RwLock<AppConfig>>,
    bl: &Arc<Mutex<Option<BacklightManager>>>,
    is_sleeping: &Arc<AtomicBool>,
    last_activity: &Arc<Mutex<std::time::Instant>>,
) -> StdinAction {
    let mut buf = [0u8; 64];
    unsafe {
        let mut pollfd = libc::pollfd {
            fd: libc::STDIN_FILENO,
            events: libc::POLLIN,
            revents: 0,
        };
        if libc::poll(&mut pollfd, 1, 0) > 0 && (pollfd.revents & libc::POLLIN) != 0 {
            let n = io::stdin().read(&mut buf).unwrap_or(0);
            if n > 0 {
                if let Ok(mut l) = last_activity.lock() {
                    *l = std::time::Instant::now();
                }
                let mut i = 0;
                while i < n {
                    let c = buf[i];
                    i += 1;

                    // If sleeping: any key in stdin wakes up!
                    if is_sleeping.load(Ordering::SeqCst) {
                        exit_sleep_power_state();
                        if let Ok(mut lock) = bl.lock() {
                            if let Some(ref mut b) = *lock {
                                b.set_brightness(b.current.max(25));
                            }
                        }
                        is_sleeping.store(false, Ordering::SeqCst);
                        if let Ok(mut l) = last_activity.lock() {
                            *l = std::time::Instant::now();
                        }
                        let (lock, cvar) = &**wakeup;
                        if let Ok(mut flag) = lock.lock() {
                            *flag = true;
                            cvar.notify_all();
                        }
                        return StdinAction::Redraw;
                    }

                    // If escape byte (27 / 0x1b), consume the full ANSI sequence so trailing
                    // bytes (like 'B' in \x1b[B from volume down / arrows) never trigger actions or exit.
                    if c == 27 {
                        if i < n && (buf[i] == b'[' || buf[i] == b'O') {
                            i += 1;
                            while i < n {
                                let b = buf[i];
                                i += 1;
                                if (b'A'..=b'Z').contains(&b) || (b'a'..=b'z').contains(&b) || b == b'~' {
                                    break;
                                }
                            }
                        }
                        continue;
                    }

                    // 'q', 'Q', or Ctrl+C: exit program
                    if c == b'q' || c == b'Q' || c == 3 {
                        return StdinAction::Exit;
                    }

                    // 'p' or 'P': toggle sleep mode
                    if c == b'p' || c == b'P' {
                        if let Ok(mut lock) = bl.lock() {
                            if let Some(ref mut b) = *lock {
                                b.set_brightness(0);
                            }
                        }
                        enter_sleep_power_state();
                        is_sleeping.store(true, Ordering::SeqCst);
                        let (lock, cvar) = &**wakeup;
                        if let Ok(mut flag) = lock.lock() {
                            *flag = true;
                            cvar.notify_all();
                        }
                        return StdinAction::Redraw;
                    }
                    let cur = if let Ok(s) = screen.read() {
                        *s
                    } else {
                        ScreenState::Screensaver
                    };
                    let global_v = if let Ok(cfg) = config.read() { cfg.vibration_strength } else { 35 };

                    if cur == ScreenState::Settings {
                        // In Settings screen: 'b' or 'm' / 'M' returns to Menu
                        if c == b'b' || c == b'm' || c == b'M' {
                            if let Ok(mut s) = screen.write() {
                                *s = ScreenState::Menu;
                            }
                            if let Ok(mut v) = vib.lock() {
                                v.pulse_scaled(30, 35, global_v);
                            }
                            let (lock, cvar) = &**wakeup;
                            if let Ok(mut flag) = lock.lock() {
                                *flag = true;
                                cvar.notify_one();
                            }
                            return StdinAction::Redraw;
                        } else if c == b'+' || c == b'=' {
                            let new_v = if let Ok(mut cfg) = config.write() {
                                cfg.vibration_enabled = true;
                                cfg.vibration_strength = cfg.effective_vibration();
                                cfg.save();
                                cfg.vibration_strength
                            } else { 100 };
                            if new_v > 0 {
                                if let Ok(mut v) = vib.lock() {
                                    v.test_pulse(new_v);
                                }
                            }
                            let (lock, cvar) = &**wakeup;
                            if let Ok(mut flag) = lock.lock() {
                                *flag = true;
                                cvar.notify_one();
                            }
                            return StdinAction::Redraw;
                        } else if c == b'-' || c == b'_' {
                            if let Ok(mut cfg) = config.write() {
                                cfg.vibration_enabled = false;
                                cfg.vibration_strength = 0;
                                cfg.save();
                            }
                            let (lock, cvar) = &**wakeup;
                            if let Ok(mut flag) = lock.lock() {
                                *flag = true;
                                cvar.notify_one();
                            }
                            return StdinAction::Redraw;
                        } else if c == b'v' || c == b'V' {
                            let new_v = if let Ok(mut cfg) = config.write() {
                                cfg.vibration_enabled = !cfg.vibration_enabled;
                                cfg.vibration_strength = cfg.effective_vibration();
                                cfg.save();
                                cfg.vibration_strength
                            } else { 0 };
                            if new_v > 0 {
                                if let Ok(mut v) = vib.lock() {
                                    v.test_pulse(new_v);
                                }
                            }
                            let (lock, cvar) = &**wakeup;
                            if let Ok(mut flag) = lock.lock() {
                                *flag = true;
                                cvar.notify_one();
                            }
                            return StdinAction::Redraw;
                        } else if c == b's' || c == b'S' {
                            if let Ok(mut cfg) = config.write() {
                                cfg.initial_screen = match cfg.initial_screen {
                                    ScreenState::Menu => ScreenState::Screensaver,
                                    _ => ScreenState::Menu,
                                };
                                cfg.save();
                            }
                            if let Ok(mut v) = vib.lock() {
                                v.pulse_scaled(26, 30, global_v);
                            }
                            let (lock, cvar) = &**wakeup;
                            if let Ok(mut flag) = lock.lock() {
                                *flag = true;
                                cvar.notify_one();
                            }
                            return StdinAction::Redraw;
                        } else if c == b't' || c == b'T' {
                            if let Ok(mut cfg) = config.write() {
                                cfg.sleep_timeout_mins = match cfg.sleep_timeout_mins {
                                    1 => 5,
                                    5 => 10,
                                    10 => 30,
                                    30 => 0,
                                    _ => 1,
                                };
                                cfg.save();
                            }
                            if let Ok(mut v) = vib.lock() {
                                v.pulse_scaled(26, 30, global_v);
                            }
                            let (lock, cvar) = &**wakeup;
                            if let Ok(mut flag) = lock.lock() {
                                *flag = true;
                                cvar.notify_one();
                            }
                            return StdinAction::Redraw;
                        } else if (b'1'..=b'6').contains(&c) {
                            let idx = (c - b'1') as usize;
                            if let Ok(mut cfg) = config.write() {
                                cfg.tiles[idx] = cfg.tiles[idx].next();
                                cfg.save();
                            }
                            if let Ok(mut v) = vib.lock() {
                                v.pulse_scaled(26, 30, global_v);
                            }
                            let (lock, cvar) = &**wakeup;
                            if let Ok(mut flag) = lock.lock() {
                                *flag = true;
                                cvar.notify_one();
                            }
                            return StdinAction::Redraw;
                        }
                    } else {
                        // In Screensaver or Menu: 'm' or 'M' toggles between Menu and Screensaver
                        if c == b'm' || c == b'M' {
                            let next = match cur {
                                ScreenState::Screensaver => ScreenState::Menu,
                                _ => ScreenState::Screensaver,
                            };
                            if let Ok(mut s) = screen.write() {
                                *s = next;
                            }
                            if let Ok(mut v) = vib.lock() {
                                v.pulse_scaled(30, 35, global_v);
                            }
                            let (lock, cvar) = &**wakeup;
                            if let Ok(mut flag) = lock.lock() {
                                *flag = true;
                                cvar.notify_one();
                            }
                            return StdinAction::Redraw;
                        } else if c == b'h' || c == b'H' {
                            let default_scr = if let Ok(cfg) = config.read() { cfg.initial_screen } else { ScreenState::Screensaver };
                            if let Ok(mut s) = screen.write() {
                                *s = default_scr;
                            }
                            if let Ok(mut v) = vib.lock() {
                                v.pulse_scaled(30, 35, global_v);
                            }
                            let (lock, cvar) = &**wakeup;
                            if let Ok(mut flag) = lock.lock() {
                                *flag = true;
                                cvar.notify_one();
                            }
                            return StdinAction::Redraw;
                        }
                    }
                }
            }
        }
    }
    StdinAction::Continue
}

fn get_term_size() -> (usize, usize) {
    unsafe {
        let mut ws: libc::winsize = std::mem::zeroed();
        if libc::ioctl(libc::STDOUT_FILENO, libc::TIOCGWINSZ, &mut ws) == 0
            && ws.ws_col > 0
            && ws.ws_row > 0
        {
            (ws.ws_col as usize, ws.ws_row as usize)
        } else {
            (40, 35)
        }
    }
}

pub(crate) fn center_text(text: &str, visual_len: usize, width: usize) -> String {
    let pad = width.saturating_sub(visual_len) / 2;
    format!("{}{}", " ".repeat(pad), text)
}

pub(crate) fn strip_ansi_len(s: &str) -> usize {
    let mut len = 0;
    let mut in_escape = false;
    for ch in s.chars() {
        if ch == '\x1b' {
            in_escape = true;
        } else if in_escape {
            if ch == 'm' {
                in_escape = false;
            }
        } else {
            len += 1;
        }
    }
    len
}

// =========================================================================
// SCREENSAVER VIEW (Unchanged, 100% preserves original interface)
// =========================================================================
fn render_screensaver(
    cols: usize,
    rows: usize,
    bat: &BatteryInfo,
    smoothed_current: f32,
    brightness_pct: u8,
    _has_input_permission: bool,
    _can_write_bl: bool,
    today_tasks: &[calendar::CalendarEvent],
) -> String {
    let now = Local::now();
    let time_str = now.format("%H:%M").to_string();
    let date_str = now.format("%A, %d %B %Y").to_string();

    let is_charging = bat.is_charging;
    let time_estimate_str = estimate_time_string(bat, smoothed_current);

    let (bat_color, icon) = if is_charging {
        ("\x1b[1;32m", "⚡") // Green charging
    } else if bat.capacity <= 15 {
        ("\x1b[1;31m", "") // Red critical
    } else if bat.capacity <= 30 {
        ("\x1b[1;33m", "") // Yellow low
    } else {
        ("\x1b[1;32m", "") // Green normal
    };

    let bar_width = cols.saturating_sub(10).clamp(16, 34);
    let bar = render_progress_bar(bat.capacity, bar_width);
    let bright_bar = render_progress_bar(brightness_pct, bar_width);
    let (big_digits, clock_width) = render_big_time(&time_str);

    let mut buf = String::with_capacity(4096);
    buf.push_str("\x1b[H"); // Cursor home

    let now_mins = (now.hour() * 60 + now.minute()) as i32;
    let mut task_lines: Vec<String> = Vec::new();
    if today_tasks.is_empty() {
        task_lines.push(" \x1b[37m —\x1b[0m".to_string());
    } else {
        task_lines.push(" \x1b[1;36m\x1b[0m".to_string());
        let max_show = 4usize;
        for ev in today_tasks.iter().take(max_show) {
            let ev_mins = (ev.hour as i32) * 60 + (ev.minute as i32);
            let diff = ev_mins - now_mins;
            let rel_tag = if ev.done {
                String::new()
            } else if diff == 0 {
                " (сейчас)".to_string()
            } else if diff > 0 {
                if diff < 60 {
                    format!(" ({}м)", diff)
                } else {
                    format!(" ({}ч)", diff / 60)
                }
            } else if -diff < 60 {
                format!(" (-{}м)", -diff)
            } else {
                format!(" (-{}ч)", -diff / 60)
            };

            let (t_color, t_icon) = if ev.done {
                ("\x1b[37m", "✓")
            } else if ev.recur == calendar::Recurrence::Yearly {
                ("\x1b[1;35m", "★")
            } else if diff <= 0 {
                ("\x1b[1;31m", "!")
            } else if diff <= 60 {
                ("\x1b[1;33m", "•")
            } else {
                ("\x1b[1;32m", "•")
            };

            let rel_len = rel_tag.chars().count();
            let max_title = cols.saturating_sub(9 + rel_len + 1);
            let title_chars = ev.title.chars().count();
            let title_fit: String = if title_chars > max_title && max_title > 1 {
                let mut s: String = ev.title.chars().take(max_title - 1).collect();
                s.push('…');
                s
            } else {
                ev.title.chars().take(max_title).collect()
            };

            task_lines.push(format!(
                " {}{} {:02}:{:02} {}\x1b[37m{}\x1b[0m",
                t_color, t_icon, ev.hour, ev.minute, title_fit, rel_tag
            ));
        }
        if today_tasks.len() > max_show {
            task_lines.push(format!("   \x1b[37m+{}\x1b[0m", today_tasks.len() - max_show));
        }
    }

    let fixed_lines = 18 + task_lines.len() + 1;
    let extra_lines = rows.saturating_sub(fixed_lines);

    let pad_top = (extra_lines * 3) / 10;
    let pad_mid = (extra_lines * 3) / 10;
    let pad_bot = extra_lines.saturating_sub(pad_top + pad_mid);

    let border_h = "═".repeat(cols);
    let border_thin = "─".repeat(cols);

    // Header
    let _ = writeln!(buf, "\x1b[1;36m{}\x1b[0m\x1b[K\r", border_h);
    let date_vis_len = date_str.chars().count();
    let centered_date = center_text(&date_str, date_vis_len, cols);
    let _ = writeln!(buf, "\x1b[1;37m{}\x1b[0m\x1b[K\r", centered_date);
    let _ = writeln!(buf, "\x1b[1;36m{}\x1b[0m\x1b[K\r", border_h);

    // Pad above clock
    for _ in 0..pad_top {
        let _ = writeln!(buf, "\x1b[K\r");
    }

    // Clock
    for line in big_digits {
        let centered = center_text(&line, clock_width, cols);
        let _ = writeln!(buf, "\x1b[1;37m{}\x1b[0m\x1b[K\r", centered);
    }

    // Pad below clock
    for _ in 0..pad_mid {
        let _ = writeln!(buf, "\x1b[K\r");
    }

    // Battery Section
    let _ = writeln!(buf, "\x1b[1;36m{}\x1b[0m\x1b[K\r", border_thin);

    let status_text = if is_charging {
        let s = bat.status.trim().to_lowercase();
        if s == "full" || bat.capacity >= 100 {
            "Заряжен"
        } else {
            "Зарядка"
        }
    } else {
        "Разрядка"
    };

    let bat_text = format!("{} {}% • {}", icon, bat.capacity, status_text);
    let bat_vis_len = bat_text.chars().count();
    let centered_bat = center_text(
        &format!("{} {}{}% \x1b[37m• {}\x1b[0m", icon, bat_color, bat.capacity, status_text),
        bat_vis_len,
        cols,
    );
    let _ = writeln!(buf, "{}\x1b[K\r", centered_bat);

    let bar_display = format!("[{}]", bar);
    let centered_bar = center_text(&format!("{}[{}]\x1b[0m", bat_color, bar), bar_display.chars().count(), cols);
    let _ = writeln!(buf, "{}\x1b[K\r", centered_bar);

    // Estimated remaining time / charge time
    let time_vis_len = strip_ansi_len(&time_estimate_str);
    let centered_time_est = center_text(&time_estimate_str, time_vis_len, cols);
    let _ = writeln!(buf, "{}\x1b[K\r", centered_time_est);

    if let (Some(v), Some(t)) = (bat.voltage_v, bat.temp_c) {
        let current_ma = smoothed_current / 1000.0;
        let vt_str = if is_charging {
            format!("+{:.0}мА • {:.2}V • {:.1}°C", current_ma, v, t)
        } else {
            format!("-{:.0}мА • {:.2}V • {:.1}°C", current_ma.abs(), v, t)
        };
        let centered_vt = center_text(&vt_str, vt_str.chars().count(), cols);
        let _ = writeln!(buf, "\x1b[37m{}\x1b[0m\x1b[K\r", centered_vt);
    } else {
        let _ = writeln!(buf, "\x1b[K\r");
    }

    // Brightness Section
    let _ = writeln!(buf, "\x1b[1;36m{}\x1b[0m\x1b[K\r", border_thin);

    let bright_text = format!("☀ {}%", brightness_pct);
    let bright_vis_len = bright_text.chars().count();
    let centered_bright = center_text(
        &format!("☀ \x1b[1;33m{}%\x1b[0m", brightness_pct),
        bright_vis_len,
        cols,
    );
    let _ = writeln!(buf, "{}\x1b[K\r", centered_bright);

    let bright_bar_display = format!("[{}]", bright_bar);
    let centered_bright_bar = center_text(
        &format!("\x1b[1;33m[{}]\x1b[0m", bright_bar),
        bright_bar_display.chars().count(),
        cols,
    );
    let _ = writeln!(buf, "{}\x1b[K\r", centered_bright_bar);

    let _ = writeln!(buf, "\x1b[1;36m{}\x1b[0m\x1b[K\r", border_thin);

    // Today's scheduled tasks (sorted by proximity)
    for tl in &task_lines {
        let _ = writeln!(buf, "{}\x1b[K\r", tl);
    }
    let _ = writeln!(buf, "\x1b[1;36m{}\x1b[0m\x1b[K\r", border_thin);

    // Pad above footer
    for _ in 0..pad_bot {
        let _ = writeln!(buf, "\x1b[K\r");
    }

    // Footer
    let _ = write!(buf, "\x1b[1;36m{}\x1b[0m\x1b[K\r", border_h);

    buf
}

// =========================================================================
// MENU VIEW (6 Cards layout matching user drawing)
// =========================================================================
fn make_card_lines(
    title: &str,
    tag: &str,
    icon: &str,
    subtitle: &str,
    status: &str,
    border_color: &str,
    title_color: &str,
) -> [String; 8] {
    let mut lines = [
        String::new(), String::new(), String::new(), String::new(),
        String::new(), String::new(), String::new(), String::new(),
    ];

    // Top border (18 chars wide: ┌ + 16×─ + ┐)
    lines[0] = format!("{}┌────────────────┐\x1b[0m", border_color);

    // Title row
    let t_vis = title.chars().count();
    let tag_vis = tag.chars().count();
    let title_line = if tag.is_empty() {
        let sp = 16usize.saturating_sub(1 + t_vis);
        format!(
            "{}│\x1b[0m {}{}{}{}│\x1b[0m",
            border_color,
            title_color,
            title,
            " ".repeat(sp),
            border_color
        )
    } else {
        let sp = 16usize.saturating_sub(2 + t_vis + tag_vis);
        format!(
            "{}│\x1b[0m {}{}{}\x1b[1;33m{}\x1b[0m {}│\x1b[0m",
            border_color,
            title_color,
            title,
            " ".repeat(sp),
            tag,
            border_color
        )
    };
    lines[1] = title_line;

    let centered = |text: &str, color: &str| -> String {
        let vis = text.chars().count();
        let pad = 16usize.saturating_sub(vis) / 2;
        let rpad = 16usize.saturating_sub(vis + pad);
        format!(
            "{}│\x1b[0m{}{}{}{}{}│\x1b[0m",
            border_color,
            " ".repeat(pad),
            color,
            text,
            " ".repeat(rpad),
            border_color
        )
    };

    lines[2] = centered("", "");
    lines[3] = centered(icon, "\x1b[1;33m");
    lines[4] = centered(subtitle, "\x1b[1;37m");
    lines[5] = centered(status, "\x1b[1;32m");
    lines[6] = centered("", "");
    lines[7] = format!("{}└────────────────┘\x1b[0m", border_color);

    lines
}

fn card_for_function(func: TileFunction) -> [String; 8] {
    match func {
        TileFunction::Screensaver => make_card_lines(
            "заставка", "", "□", "ЭКРАН", "[Активно]",
            "\x1b[1;36m", "\x1b[1;37m",
        ),
        TileFunction::Calendar => make_card_lines(
            "календарь", "", "[  ]", "ЗАДАЧИ", "",
            "\x1b[1;34m", "\x1b[1;37m",
        ),
        TileFunction::Timer => make_card_lines(
            "таймер", "", "[ ⏱ ]", "УЧЁТ", "",
            "\x1b[1;32m", "\x1b[1;37m",
        ),
        TileFunction::Settings => make_card_lines(
            "настройки", "", "[ ⚙ ]", "СИСТЕМА", "",
            "\x1b[1;33m", "\x1b[1;37m",
        ),
        TileFunction::Empty => make_card_lines(
            "пусто", "", "", "-", "",
            "\x1b[37m", "\x1b[37m",
        ),
    }
}

fn render_menu(
    cols: usize,
    _rows: usize,
    bat: &BatteryInfo,
    smoothed_current: f32,
    cfg: &AppConfig,
) -> String {
    let now = Local::now();
    let time_short = now.format("%H:%M").to_string();
    let compact_time_left = estimate_compact_time_string(bat, smoothed_current);

    let is_charging = bat.is_charging;
    let (bat_color, icon) = if is_charging {
        ("\x1b[1;32m", "⚡")
    } else if bat.capacity <= 15 {
        ("\x1b[1;31m", "")
    } else if bat.capacity <= 30 {
        ("\x1b[1;33m", "")
    } else {
        ("\x1b[1;32m", "")
    };

    let mut buf = String::with_capacity(4096);
    buf.push_str("\x1b[H"); // Cursor home

    let border_h = "═".repeat(cols);
    let border_thin = "─".repeat(cols);

    // 1. Header (Status bar with Time & Battery) - Line 1
    let _ = writeln!(buf, "\x1b[1;36m{}\x1b[0m\x1b[K\r", border_h);

    // Line 2
    let left_header = format!(" \x1b[1;37m{}\x1b[0m  \x1b[1;33m{}\x1b[0m", time_short, compact_time_left);
    let right_header = format!("{}{}% {}\x1b[0m ", bat_color, bat.capacity, icon);
    let left_vis = strip_ansi_len(&left_header);
    let right_vis = strip_ansi_len(&right_header) + 2; // +2 safety buffer for double-width emoji
    let spaces = cols.saturating_sub(left_vis + right_vis);
    let _ = writeln!(buf, "{}{}{}\x1b[K\r", left_header, " ".repeat(spaces), right_header);

    // Line 3
    let _ = writeln!(buf, "\x1b[1;36m{}\x1b[0m\x1b[K\r", border_thin);

    // 2. 6 Cards Grid (2 columns x 3 rows) driven by user configuration
    let c0 = card_for_function(cfg.tiles[0]);
    let c1 = card_for_function(cfg.tiles[1]);
    let c2 = card_for_function(cfg.tiles[2]);
    let c3 = card_for_function(cfg.tiles[3]);
    let c4 = card_for_function(cfg.tiles[4]);
    let c5 = card_for_function(cfg.tiles[5]);

    let _ = writeln!(buf, "\x1b[K\r"); // Blank line 4

    // Row 1 of cards (lines 4..11)
    for i in 0..8 {
        let _ = writeln!(buf, " {}  {}\x1b[K\r", c0[i], c1[i]);
    }
    let _ = writeln!(buf, "\x1b[K\r"); // Gap line 12

    // Row 2 of cards (lines 13..20)
    for i in 0..8 {
        let _ = writeln!(buf, " {}  {}\x1b[K\r", c2[i], c3[i]);
    }
    let _ = writeln!(buf, "\x1b[K\r"); // Gap line 21

    // Row 3 of cards (lines 22..29)
    for i in 0..8 {
        let _ = writeln!(buf, " {}  {}\x1b[K\r", c4[i], c5[i]);
    }
    let _ = writeln!(buf, "\x1b[K\r"); // Blank line 30

    // 3. Footer Section (Battery Progress Bar as drawn)
    let _ = writeln!(buf, "\x1b[1;36m{}\x1b[0m\x1b[K\r", border_thin); // Line 31

    let bar_width = cols.saturating_sub(14).clamp(16, 26);
    let bar = render_progress_bar(bat.capacity, bar_width);
    let bar_display = format!("[{}]", bar);
    let centered_bar = center_text(&format!("{}[{}]\x1b[0m", bat_color, bar), bar_display.chars().count(), cols);
    let _ = writeln!(buf, "{}\x1b[K\r", centered_bar); // Line 32

    let _ = write!(buf, "\x1b[1;36m{}\x1b[0m\x1b[K\r", border_h); // Line 33 (NO NEWLINE on last row!)

    buf
}

// =========================================================================
// SETTINGS VIEW (Interactive configuration: Haptics, Startup, Tile Mapping)
// =========================================================================
fn settings_total_content_lines() -> usize {
    // 27 lines up to end of tiles + 5 lines (theme section) + spacer + header + 2 lines per app + trailing spacer
    32 + 1 + (ScreenState::ALL.len() * 2) + 1
}

fn settings_max_scroll(rows: usize) -> usize {
    let visible_rows = rows.saturating_sub(6).max(10);
    settings_total_content_lines().saturating_sub(visible_rows)
}

fn render_settings(
    cols: usize,
    rows: usize,
    bat: &BatteryInfo,
    smoothed_current: f32,
    cfg: &AppConfig,
    scroll: usize,
) -> String {
    let now = Local::now();
    let time_short = now.format("%H:%M").to_string();
    let compact_time_left = estimate_compact_time_string(bat, smoothed_current);

    let is_charging = bat.is_charging;
    let (bat_color, icon) = if is_charging {
        ("\x1b[1;32m", "⚡")
    } else if bat.capacity <= 15 {
        ("\x1b[1;31m", "")
    } else if bat.capacity <= 30 {
        ("\x1b[1;33m", "")
    } else {
        ("\x1b[1;32m", "")
    };

    let mut buf = String::with_capacity(4096);
    buf.push_str("\x1b[H"); // Cursor home

    let border_h = "═".repeat(cols);
    let border_thin = "─".repeat(cols);

    // Fixed Header (5 lines: rows 0..4, y = 0..160)
    let _ = writeln!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_h);
    let left_header = format!(" \x1b[1;37m{}\x1b[0m  \x1b[1;33m{}\x1b[0m", time_short, compact_time_left);
    let right_header = format!("{}{}% {}\x1b[0m ", bat_color, bat.capacity, icon);
    let left_vis = strip_ansi_len(&left_header);
    let right_vis = strip_ansi_len(&right_header) + 2;
    let spaces = cols.saturating_sub(left_vis + right_vis);
    let _ = writeln!(buf, "{}{}{}\x1b[K\r", left_header, " ".repeat(spaces), right_header);
    let _ = writeln!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_thin);
    let title = "⚙  НАСТРОЙКИ";
    let title_centered = center_text(&format!("\x1b[1;33m{}\x1b[0m", title), title.chars().count(), cols);
    let _ = writeln!(buf, "{}\x1b[K\r", title_centered);
    let _ = writeln!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_h);

    // Build scrollable content lines
    let mut lines: Vec<String> = Vec::with_capacity(48);
    let pair_w: usize = if cols < 44 { 16 } else { 18 };
    let pair_gap = if cols < 44 { " " } else { "   " };

    // Line 0: blank spacer
    lines.push(String::new());

    let make_pair_box = |active: bool, color_on: &str, label: &str| -> (String, String, String) {
        let color = if active { color_on } else { "\x1b[37m" };
        let marker = if active { "●" } else { "○" };
        let text = format!("{} {}", marker, label);
        let vis = text.chars().count();
        let left_pad = pair_w.saturating_sub(vis) / 2;
        let right_pad = pair_w.saturating_sub(vis + left_pad);
        let top = format!("{}┌{}┐\x1b[0m", color, "─".repeat(pair_w));
        let mid = format!(
            "{}│{}{}{}{}│\x1b[0m",
            color,
            " ".repeat(left_pad),
            text,
            " ".repeat(right_pad),
            color
        );
        let bot = format!("{}└{}┘\x1b[0m", color, "─".repeat(pair_w));
        (top, mid, bot)
    };

    // Lines 1..4: Section 1 (Vibration)
    lines.push(" \x1b[1;36m▶ 1. ВИБРО:\x1b[0m".to_string());
    let (v_on_t, v_on_m, v_on_b) = make_pair_box(cfg.vibration_enabled, "\x1b[1;32m", "ВКЛ");
    let (v_off_t, v_off_m, v_off_b) = make_pair_box(!cfg.vibration_enabled, "\x1b[1;31m", "ВЫКЛ");
    lines.push(format!(" {}{}{}", v_on_t, pair_gap, v_off_t));
    lines.push(format!(" {}{}{}", v_on_m, pair_gap, v_off_m));
    lines.push(format!(" {}{}{}", v_on_b, pair_gap, v_off_b));

    // Line 5: spacer
    lines.push(String::new());

    // Lines 6..9: Section 2 (Initial Screen, fits 40 cols: 1+7+1+22+1+7 = 39)
    lines.push(" \x1b[1;36m▶ 2. СТАРТ:\x1b[0m".to_string());
    let scr_txt = format!("● {}", cfg.initial_screen.label());
    let scr_vis = scr_txt.chars().count();
    let scr_lpad = 20usize.saturating_sub(scr_vis) / 2;
    let scr_rpad = 20usize.saturating_sub(scr_vis + scr_lpad);
    lines.push(" \x1b[1;33m┌─────┐\x1b[0m \x1b[1;32m┌────────────────────┐\x1b[0m \x1b[1;33m┌─────┐\x1b[0m".to_string());
    lines.push(format!(
        " \x1b[1;33m│  ◀  │\x1b[0m \x1b[1;32m│{}{}{}│\x1b[0m \x1b[1;33m│  ▶  │\x1b[0m",
        " ".repeat(scr_lpad),
        scr_txt,
        " ".repeat(scr_rpad)
    ));
    lines.push(" \x1b[1;33m└─────┘\x1b[0m \x1b[1;32m└────────────────────┘\x1b[0m \x1b[1;33m└─────┘\x1b[0m".to_string());

    // Line 10: spacer
    lines.push(String::new());

    // Lines 11..14: Section 3 (Sleep Timeout, fits 40 cols: 1+6*4+7+4 = 36)
    lines.push(" \x1b[1;36m▶ 3. СОН:\x1b[0m".to_string());
    let make_timeout_box = |active: bool, label: &str, inner_w: usize| -> (String, String, String) {
        let color = if active { "\x1b[1;32m" } else { "\x1b[37m" };
        let marker = if active { "●" } else { " " };
        let text = format!("{}{}", marker, label);
        let vis = text.chars().count();
        let pad_r = inner_w.saturating_sub(vis);
        let top = format!("{}┌{}┐\x1b[0m", color, "─".repeat(inner_w));
        let mid = format!("{}│{}{}│\x1b[0m", color, text, " ".repeat(pad_r));
        let bot = format!("{}└{}┘\x1b[0m", color, "─".repeat(inner_w));
        (top, mid, bot)
    };
    let (t1_t, t1_m, t1_b) = make_timeout_box(cfg.sleep_timeout_mins == 1, "1м", 4);
    let (t5_t, t5_m, t5_b) = make_timeout_box(cfg.sleep_timeout_mins == 5, "5м", 4);
    let (t10_t, t10_m, t10_b) = make_timeout_box(cfg.sleep_timeout_mins == 10, "10м", 4);
    let (t30_t, t30_m, t30_b) = make_timeout_box(cfg.sleep_timeout_mins == 30, "30м", 4);
    let (tn_t, tn_m, tn_b) = make_timeout_box(cfg.sleep_timeout_mins == 0, "Выкл", 5);
    lines.push(format!(" {} {} {} {} {}", t1_t, t5_t, t10_t, t30_t, tn_t));
    lines.push(format!(" {} {} {} {} {}", t1_m, t5_m, t10_m, t30_m, tn_m));
    lines.push(format!(" {} {} {} {} {}", t1_b, t5_b, t10_b, t30_b, tn_b));

    // Line 15: spacer
    lines.push(String::new());

    // Lines 16..25: Section 4 (Tiles)
    lines.push(" \x1b[1;36m▶ 4. ПЛИТКИ:\x1b[0m".to_string());
    let make_tile_btn = |num: usize, func: TileFunction| -> (String, String, String) {
        let color = match func {
            TileFunction::Screensaver => "\x1b[1;36m",
            TileFunction::Calendar => "\x1b[1;34m",
            TileFunction::Timer => "\x1b[1;32m",
            TileFunction::Settings => "\x1b[1;33m",
            TileFunction::Empty => "\x1b[37m",
        };
        let top = format!("{}┌{}┐\x1b[0m", color, "─".repeat(pair_w));
        let name = func.label();
        let name_vis = name.chars().count();
        let inner_txt_w = pair_w.saturating_sub(4);
        let pad = inner_txt_w.saturating_sub(name_vis);
        let mid = format!("{}│\x1b[0m \x1b[1;37m{}. {}{}\x1b[0m{}│\x1b[0m", color, num, name, " ".repeat(pad), color);
        let bot = format!("{}└{}┘\x1b[0m", color, "─".repeat(pair_w));
        (top, mid, bot)
    };
    let (t0_top, t0_mid, t0_bot) = make_tile_btn(1, cfg.tiles[0]);
    let (t1_top, t1_mid, t1_bot) = make_tile_btn(2, cfg.tiles[1]);
    let (t2_top, t2_mid, t2_bot) = make_tile_btn(3, cfg.tiles[2]);
    let (t3_top, t3_mid, t3_bot) = make_tile_btn(4, cfg.tiles[3]);
    let (t4_top, t4_mid, t4_bot) = make_tile_btn(5, cfg.tiles[4]);
    let (t5_top, t5_mid, t5_bot) = make_tile_btn(6, cfg.tiles[5]);

    lines.push(format!(" {}{}{}", t0_top, pair_gap, t1_top));
    lines.push(format!(" {}{}{}", t0_mid, pair_gap, t1_mid));
    lines.push(format!(" {}{}{}", t0_bot, pair_gap, t1_bot));
    lines.push(format!(" {}{}{}", t2_top, pair_gap, t3_top));
    lines.push(format!(" {}{}{}", t2_mid, pair_gap, t3_mid));
    lines.push(format!(" {}{}{}", t2_bot, pair_gap, t3_bot));
    lines.push(format!(" {}{}{}", t4_top, pair_gap, t5_top));
    lines.push(format!(" {}{}{}", t4_mid, pair_gap, t5_mid));
    lines.push(format!(" {}{}{}", t4_bot, pair_gap, t5_bot));

    // Line 26: spacer
    lines.push(String::new());

    // Lines 27..30: Section 5 (Theme selector)
    lines.push(" \x1b[1;36m▶ 5. ТЕМА:\x1b[0m".to_string());
    let th_txt = format!("● {}", cfg.theme.label());
    let th_vis = th_txt.chars().count();
    let th_lpad = 20usize.saturating_sub(th_vis) / 2;
    let th_rpad = 20usize.saturating_sub(th_vis + th_lpad);
    lines.push(" \x1b[1;33m┌─────┐\x1b[0m \x1b[1;32m┌────────────────────┐\x1b[0m \x1b[1;33m┌─────┐\x1b[0m".to_string());
    lines.push(format!(
        " \x1b[1;33m│  ◀  │\x1b[0m \x1b[1;32m│{}{}{}│\x1b[0m \x1b[1;33m│  ▶  │\x1b[0m",
        " ".repeat(th_lpad),
        th_txt,
        " ".repeat(th_rpad)
    ));
    lines.push(" \x1b[1;33m└─────┘\x1b[0m \x1b[1;32m└────────────────────┘\x1b[0m \x1b[1;33m└─────┘\x1b[0m".to_string());

    // Line 31: spacer
    lines.push(String::new());

    // Section 6: All Apps & Descriptions
    lines.push(" \x1b[1;36m▶ 6. ЭКРАНЫ:\x1b[0m".to_string());
    for app in ScreenState::ALL {
        lines.push(format!("   \x1b[1;37m• {}\x1b[0m", app.label()));
        lines.push(format!("     \x1b[37m{}\x1b[0m", app.description()));
    }

    // Trailing spacer
    lines.push(String::new());

    let visible_rows = rows.saturating_sub(6).max(10);
    let max_scroll = lines.len().saturating_sub(visible_rows);
    let eff_scroll = scroll.min(max_scroll);

    for i in 0..visible_rows {
        if let Some(l) = lines.get(eff_scroll + i) {
            let _ = writeln!(buf, "{}\x1b[K\r", l);
        } else {
            let _ = writeln!(buf, "\x1b[K\r");
        }
    }

    // Bottom border (NO NEWLINE!)
    let _ = write!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_h);

    buf
}

// =========================================================================
// MAIN RUNTIME LOOP
// =========================================================================
fn main() {
    let _raw = RawTerminal::enter();
    apply_cpu_optimizations();

    let loaded_config = AppConfig::load();
    loaded_config.theme.apply_to_vt();
    let config = Arc::new(RwLock::new(loaded_config));
    let initial_screen = if let Ok(cfg) = config.read() {
        cfg.initial_screen
    } else {
        ScreenState::Screensaver
    };

    let wakeup = Arc::new((Mutex::new(false), Condvar::new()));
    let vibrator = Arc::new(Mutex::new(Vibrator::new()));
    let backlight = Arc::new(Mutex::new(BacklightManager::new()));
    let screen_state = Arc::new(RwLock::new(initial_screen));
    let is_sleeping = Arc::new(AtomicBool::new(false));
    let last_activity = Arc::new(Mutex::new(std::time::Instant::now()));
    let calendar = Arc::new(Mutex::new(calendar::CalendarState::load()));
    let timer_state = Arc::new(Mutex::new(timer::TimerState::new()));
    let settings_scroll = Arc::new(AtomicUsize::new(0));

    let has_input_permission = spawn_input_listener(
        Arc::clone(&backlight),
        Arc::clone(&vibrator),
        Arc::clone(&screen_state),
        Arc::clone(&wakeup),
        Arc::clone(&config),
        Arc::clone(&is_sleeping),
        Arc::clone(&last_activity),
        Arc::clone(&calendar),
        Arc::clone(&timer_state),
        Arc::clone(&settings_scroll),
    );

    let bat_path = resolve_battery_path();
    let initial_bat = read_battery_info(&bat_path);
    let battery_shared = Arc::new(RwLock::new(initial_bat));

    let bat_shared_clone = Arc::clone(&battery_shared);
    let wakeup_clone = Arc::clone(&wakeup);
    let vibrator_clone = Arc::clone(&vibrator);
    let config_clone = Arc::clone(&config);
    let is_sleeping_charger = Arc::clone(&is_sleeping);

    // Energy-optimized charger connection & battery monitoring loop:
    thread::spawn(move || {
        let mut prev_info = {
            if let Ok(lock) = bat_shared_clone.read() {
                lock.clone()
            } else {
                read_battery_info(&bat_path)
            }
        };

        let mut counter = 0u32;

        loop {
            let is_sleeping = is_sleeping_charger.load(Ordering::SeqCst);
            let sleep_dur = if is_sleeping { 10000 } else { 2000 };
            thread::sleep(Duration::from_millis(sleep_dur));
            counter += 1;

            let is_charging = check_is_charging(&bat_path);

            if is_charging != prev_info.is_charging {
                let global_v = if let Ok(c) = config_clone.read() { c.vibration_strength } else { 35 };
                if let Ok(mut v) = vibrator_clone.lock() {
                    if is_charging {
                        v.pulse_scaled(50, 45, global_v); // 50ms pulse on connect
                    } else {
                        v.pulse_scaled(30, 35, global_v); // 30ms pulse on disconnect
                    }
                }
                prev_info.is_charging = is_charging;

                let new_info = read_battery_info(&bat_path);
                prev_info = new_info.clone();
                if let Ok(mut lock) = bat_shared_clone.write() {
                    *lock = new_info;
                }
                if !is_sleeping {
                    let (lock, cvar) = &*wakeup_clone;
                    if let Ok(mut flag) = lock.lock() {
                        *flag = true;
                        cvar.notify_one();
                    }
                }
            } else if !is_sleeping && counter >= 5 {
                // Every ~10 seconds while awake: poll battery status and level
                counter = 0;
                let new_info = read_battery_info(&bat_path);
                let capacity_changed = new_info.capacity != prev_info.capacity;
                prev_info = new_info.clone();
                if let Ok(mut lock) = bat_shared_clone.write() {
                    *lock = new_info;
                }
                // Only wake main render thread if capacity or status changed
                if capacity_changed {
                    let (lock, cvar) = &*wakeup_clone;
                    if let Ok(mut flag) = lock.lock() {
                        *flag = true;
                        cvar.notify_one();
                    }
                }
            }
        }
    });

    let mut smoother = CurrentSmoother::new();
    let mut prev_scr = initial_screen;

    loop {
        // Sleep state handling: wait on condvar indefinitely with zero CPU usage
        if is_sleeping.load(Ordering::SeqCst) {
            ensure_display_blanked();
            let (lock, cvar) = &*wakeup;
            if let Ok(mut flag) = lock.lock() {
                while is_sleeping.load(Ordering::SeqCst) && !*flag {
                    match cvar.wait(flag) {
                        Ok(f) => flag = f,
                        Err(e) => {
                            flag = e.into_inner();
                            break;
                        }
                    }
                }
                *flag = false;
            }
            // Waking up: clean terminal wipe before rendering
            print!("\x1b[2J\x1b[H");
            stdout().flush().ok();
            continue;
        }

        match check_stdin_keys(&screen_state, &vibrator, &wakeup, &config, &backlight, &is_sleeping, &last_activity) {
            StdinAction::Exit => {
                if let (Ok(mut t), Ok(mut cal)) = (timer_state.lock(), calendar.lock()) {
                    t.stop_and_save(&mut cal);
                }
                break;
            }
            StdinAction::Redraw => {}
            StdinAction::Continue => {}
        }

        let (cols, rows) = get_term_size();

        let bat = if let Ok(lock) = battery_shared.read() {
            lock.clone()
        } else {
            continue;
        };

        let raw_current = bat.current_now_ua.unwrap_or(0.0);
        let smoothed_current = smoother.update(raw_current);

        let (brightness_pct, can_write_bl) = if let Ok(lock) = backlight.lock() {
            if let Some(ref b) = *lock {
                (b.percent(), b.has_write_permission)
            } else {
                (100, false)
            }
        } else {
            (100, false)
        };

        let current_scr = if let Ok(s) = screen_state.read() {
            *s
        } else {
            ScreenState::Screensaver
        };

        if current_scr != prev_scr {
            print!("\x1b[2J\x1b[H"); // Clean wipe on screen transition
            stdout().flush().ok();
            prev_scr = current_scr;
        }

        let frame_buffer = match current_scr {
            ScreenState::Screensaver => {
                let today_tasks: Vec<calendar::CalendarEvent> = if let Ok(cal) = calendar.lock() {
                    cal.today_tasks_by_proximity(Local::now()).into_iter().cloned().collect()
                } else {
                    Vec::new()
                };
                render_screensaver(
                    cols,
                    rows,
                    &bat,
                    smoothed_current,
                    brightness_pct,
                    has_input_permission,
                    can_write_bl,
                    &today_tasks,
                )
            }
            ScreenState::Menu => {
                let cfg = if let Ok(c) = config.read() {
                    c.clone()
                } else {
                    AppConfig::default()
                };
                render_menu(
                    cols,
                    rows,
                    &bat,
                    smoothed_current,
                    &cfg,
                )
            }
            ScreenState::Settings => {
                let cfg = if let Ok(c) = config.read() {
                    c.clone()
                } else {
                    AppConfig::default()
                };
                render_settings(
                    cols,
                    rows,
                    &bat,
                    smoothed_current,
                    &cfg,
                    settings_scroll.load(Ordering::SeqCst),
                )
            }
            ScreenState::Calendar => {
                if let Ok(cal) = calendar.lock() {
                    calendar::render_calendar(cols, rows, &bat, smoothed_current, &cal)
                } else {
                    String::new()
                }
            }
            ScreenState::Timer => {
                match (timer_state.lock(), calendar.lock()) {
                    (Ok(t), Ok(cal)) => {
                        timer::render_timer(cols, rows, &bat, smoothed_current, &t, &cal)
                    }
                    _ => String::new(),
                }
            }
        };

        // Atomic flush of entire screen buffer
        print!("{}", frame_buffer);
        stdout().flush().ok();

        // Event-driven wait: on Screensaver, sleep until the start of the next minute (:00);
        // on interactive screens (Menu, Settings), update every second (:00.000).
        let now = Local::now();
        let wait_ms = match current_scr {
            ScreenState::Screensaver => {
                let sec = now.second() as u64;
                let subsec = now.timestamp_subsec_millis() as u64;
                let ms_to_next_minute = (60 - sec) * 1000 - subsec;
                ms_to_next_minute.clamp(50, 60000)
            }
            _ => {
                let millis_now = now.timestamp_subsec_millis() as u64;
                (1000 - millis_now).clamp(50, 1000)
            }
        };

        let (lock, cvar) = &*wakeup;
        if let Ok(mut flag) = lock.lock() {
            if !*flag {
                let _ = cvar.wait_timeout(flag, Duration::from_millis(wait_ms));
            } else {
                *flag = false;
            }
        }
    }
}

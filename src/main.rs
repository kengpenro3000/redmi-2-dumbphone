use std::fs;
use std::io::{self, stdout, Read, Write};
use std::os::unix::io::AsRawFd;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;
use chrono::{Local, Timelike};
use std::fmt::Write as FmtWrite;

mod calendar;

// =========================================================================
// SCREEN STATE & CONFIG MANAGEMENT
// =========================================================================
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum ScreenState {
    Screensaver,
    Menu,
    Settings,
    Calendar,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
enum TileFunction {
    Screensaver,
    Calendar,
    Settings,
    Empty,
}

impl TileFunction {
    fn label(&self) -> &'static str {
        match self {
            TileFunction::Screensaver => "Заставка",
            TileFunction::Calendar => "Календарь",
            TileFunction::Settings => "Настройки",
            TileFunction::Empty => "Пусто",
        }
    }

    fn next(&self) -> Self {
        match self {
            TileFunction::Screensaver => TileFunction::Calendar,
            TileFunction::Calendar => TileFunction::Settings,
            TileFunction::Settings => TileFunction::Empty,
            TileFunction::Empty => TileFunction::Screensaver,
        }
    }

    fn to_str(&self) -> &'static str {
        match self {
            TileFunction::Screensaver => "screensaver",
            TileFunction::Calendar => "calendar",
            TileFunction::Settings => "settings",
            TileFunction::Empty => "empty",
        }
    }

    fn from_str(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "screensaver" | "заставка" => TileFunction::Screensaver,
            "calendar" | "календарь" => TileFunction::Calendar,
            "settings" | "настройки" => TileFunction::Settings,
            _ => TileFunction::Empty,
        }
    }
}

#[derive(Clone, Debug)]
struct AppConfig {
    vibration_enabled: bool,
    vibration_strength: u8,
    initial_screen: ScreenState,
    sleep_timeout_mins: u32,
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
            tiles: [
                TileFunction::Screensaver,
                TileFunction::Calendar,
                TileFunction::Settings,
                TileFunction::Empty,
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
                            if v.eq_ignore_ascii_case("menu") {
                                cfg.initial_screen = ScreenState::Menu;
                            } else {
                                cfg.initial_screen = ScreenState::Screensaver;
                            }
                        }
                        "sleep_timeout_mins" => {
                            if let Ok(val) = v.parse::<u32>() {
                                cfg.sleep_timeout_mins = match val {
                                    1 | 5 | 10 | 30 => val,
                                    _ => 0,
                                };
                            }
                        }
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
            "vibration_enabled={}\nvibration_strength={}\ninitial_screen={}\nsleep_timeout_mins={}\ntile_0={}\ntile_1={}\ntile_2={}\ntile_3={}\ntile_4={}\ntile_5={}\n",
            self.vibration_enabled,
            self.effective_vibration(),
            match self.initial_screen {
                ScreenState::Menu => "Menu",
                _ => "Screensaver",
            },
            self.sleep_timeout_mins,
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
        let mut prev_screen = if let Ok(s) = screen.read() { *s } else { ScreenState::Screensaver };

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
                                            // In Settings screen: volume buttons toggle vibration ON/OFF
                                            if ev.code == 115 {
                                                // Vol+: Turn ON
                                                let new_v = if let Ok(mut c) = config.write() {
                                                    c.vibration_enabled = true;
                                                    c.vibration_strength = c.effective_vibration();
                                                    c.save();
                                                    c.vibration_strength
                                                } else { 100 };
                                                if new_v > 0 {
                                                    if let Ok(mut v) = vib.lock() {
                                                        v.test_pulse(new_v);
                                                    }
                                                }
                                                changed = true;
                                            } else if ev.code == 114 {
                                                // Vol-: Turn OFF
                                                if let Ok(mut c) = config.write() {
                                                    c.vibration_enabled = false;
                                                    c.vibration_strength = 0;
                                                    c.save();
                                                }
                                                changed = true;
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
                                    // Discrete KEY_MENU (139) / KEY_APPSELECT (580) -> switch to previous opened page (Android style)
                                    else if ev.code == 139 || ev.code == 580 || ev.code == 217 {
                                        let cur_scr = if let Ok(s) = screen.read() { *s } else { ScreenState::Screensaver };
                                        let next_scr = if prev_screen != cur_scr {
                                            prev_screen
                                        } else {
                                            match cur_scr {
                                                ScreenState::Screensaver => ScreenState::Menu,
                                                ScreenState::Menu => ScreenState::Screensaver,
                                                ScreenState::Settings | ScreenState::Calendar => ScreenState::Menu,
                                            }
                                        };
                                        prev_screen = cur_scr;
                                        if let Ok(mut s) = screen.write() {
                                            *s = next_scr;
                                        }
                                        let global_v = if let Ok(c) = config.read() { c.vibration_strength } else { 35 };
                                        if let Ok(mut v) = vib.lock() {
                                            v.pulse_scaled(30, 35, global_v);
                                        }
                                        changed = true;
                                    }
                                    // Discrete KEY_HOMEPAGE (172) -> open default startup screen
                                    else if ev.code == 172 {
                                        let cur_scr = if let Ok(s) = screen.read() { *s } else { ScreenState::Screensaver };
                                        let default_scr = if let Ok(c) = config.read() { c.initial_screen } else { ScreenState::Screensaver };
                                        if cur_scr != default_scr {
                                            prev_screen = cur_scr;
                                            if let Ok(mut s) = screen.write() {
                                                *s = default_scr;
                                            }
                                            changed = true;
                                        }
                                        let global_v = if let Ok(c) = config.read() { c.vibration_strength } else { 35 };
                                        if let Ok(mut v) = vib.lock() {
                                            v.pulse_scaled(30, 35, global_v);
                                        }
                                    }
                                    // Discrete KEY_BACK (158)
                                    else if ev.code == 158 {
                                        let cur_scr = if let Ok(s) = screen.read() { *s } else { ScreenState::Screensaver };
                                        let next_scr = match cur_scr {
                                            ScreenState::Settings | ScreenState::Calendar => ScreenState::Menu,
                                            ScreenState::Menu => ScreenState::Screensaver,
                                            ScreenState::Screensaver => ScreenState::Screensaver,
                                        };
                                        if cur_scr != next_scr {
                                            prev_screen = cur_scr;
                                            if let Ok(mut s) = screen.write() {
                                                *s = next_scr;
                                            }
                                            changed = true;
                                        }
                                        let global_v = if let Ok(c) = config.read() { c.vibration_strength } else { 35 };
                                        if let Ok(mut v) = vib.lock() {
                                            v.pulse_scaled(30, 35, global_v);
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
                                                if cur_x < 260 {
                                                    // Capacitive [MENU] button (Left, center X = 160) -> switch to previous opened page (Android style)
                                                    let next_scr = if prev_screen != cur_scr {
                                                        prev_screen
                                                    } else {
                                                        match cur_scr {
                                                            ScreenState::Screensaver => ScreenState::Menu,
                                                            ScreenState::Menu => ScreenState::Screensaver,
                                                            ScreenState::Settings | ScreenState::Calendar => ScreenState::Menu,
                                                        }
                                                    };
                                                    prev_screen = cur_scr;
                                                    if let Ok(mut s) = screen.write() {
                                                        *s = next_scr;
                                                    }
                                                    if let Ok(mut v) = vib.lock() {
                                                        v.pulse_scaled(30, 35, global_v);
                                                    }
                                                    changed = true;
                                                } else if cur_x <= 460 {
                                                    // Capacitive [HOME] button (Center, center X = 360) -> navigate to default startup screen
                                                    let default_scr = if let Ok(c) = config.read() { c.initial_screen } else { ScreenState::Screensaver };
                                                    if cur_scr != default_scr {
                                                        prev_screen = cur_scr;
                                                        if let Ok(mut s) = screen.write() {
                                                            *s = default_scr;
                                                        }
                                                        changed = true;
                                                    }
                                                    if let Ok(mut v) = vib.lock() {
                                                        v.pulse_scaled(30, 35, global_v);
                                                    }
                                                } else {
                                                    // Capacitive [BACK] button (Right, center X = 560)
                                                    let next_scr = match cur_scr {
                                                        ScreenState::Settings | ScreenState::Calendar => ScreenState::Menu,
                                                        ScreenState::Menu => ScreenState::Screensaver,
                                                        ScreenState::Screensaver => ScreenState::Screensaver,
                                                    };
                                                    if cur_scr != next_scr {
                                                        prev_screen = cur_scr;
                                                        if let Ok(mut s) = screen.write() {
                                                            *s = next_scr;
                                                        }
                                                        changed = true;
                                                    }
                                                    if let Ok(mut v) = vib.lock() {
                                                        v.pulse_scaled(30, 35, global_v);
                                                    }
                                                }
                                            }
                                            // Active Screen area (0 <= Y <= 1280)
                                            else if cur_y <= 1280 {
                                                if cur_scr == ScreenState::Screensaver {
                                                    // Tapping anywhere on screensaver opens Menu with tactile feedback
                                                    prev_screen = ScreenState::Screensaver;
                                                    if let Ok(mut s) = screen.write() {
                                                        *s = ScreenState::Menu;
                                                    }
                                                    if let Ok(mut v) = vib.lock() {
                                                        v.pulse_scaled(26, 30, global_v);
                                                    }
                                                    changed = true;
                                                } else if cur_scr == ScreenState::Menu {
                                                    // Menu screen tile taps
                                                    let tile_idx = if cur_y <= 480 {
                                                        if cur_x <= 360 { 0 } else { 1 }
                                                    } else if cur_y <= 880 {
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
                                                            prev_screen = ScreenState::Menu;
                                                            if let Ok(mut s) = screen.write() {
                                                                *s = ScreenState::Screensaver;
                                                            }
                                                            changed = true;
                                                        }
                                                        TileFunction::Settings => {
                                                            prev_screen = ScreenState::Menu;
                                                            if let Ok(mut s) = screen.write() {
                                                                *s = ScreenState::Settings;
                                                            }
                                                            changed = true;
                                                        }
                                                        TileFunction::Calendar => {
                                                            prev_screen = ScreenState::Menu;
                                                            if let Ok(mut s) = screen.write() {
                                                                *s = ScreenState::Calendar;
                                                            }
                                                            changed = true;
                                                        }
                                                        TileFunction::Empty => {}
                                                    }
                                                    if let Ok(mut v) = vib.lock() {
                                                        v.pulse_scaled(26, 30, global_v);
                                                    }
                                                } else if cur_scr == ScreenState::Settings {
                                                    // Settings screen interaction (matches 37-line boxed layout on 720x1280)
                                                    if cur_y >= 160 && cur_y <= 295 {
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
                                                    } else if cur_y > 295 && cur_y <= 425 {
                                                        // 2. Initial Screen: [ Заставка ] [ Меню ]
                                                        if let Ok(mut c) = config.write() {
                                                            if cur_x < 360 {
                                                                c.initial_screen = ScreenState::Screensaver;
                                                            } else {
                                                                c.initial_screen = ScreenState::Menu;
                                                            }
                                                            c.save();
                                                        }
                                                        if let Ok(mut v) = vib.lock() {
                                                            v.pulse_scaled(26, 30, global_v);
                                                        }
                                                        changed = true;
                                                    } else if cur_y > 425 && cur_y <= 560 {
                                                        // 3. Sleep Timeout: [ 1м ] [ 5м ] [ 10м ] [ 30м ] [ Выкл ]
                                                        if let Ok(mut c) = config.write() {
                                                            if cur_x < 150 {
                                                                c.sleep_timeout_mins = 1;
                                                            } else if cur_x < 290 {
                                                                c.sleep_timeout_mins = 5;
                                                            } else if cur_x < 430 {
                                                                c.sleep_timeout_mins = 10;
                                                            } else if cur_x < 570 {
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
                                                    } else if cur_y > 560 && cur_y <= 975 {
                                                        // 4. Tile mapping (2x3 grid)
                                                        let slot_idx = if cur_y <= 715 {
                                                            if cur_x < 360 { 0 } else { 1 }
                                                        } else if cur_y <= 845 {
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
                                                    } else if cur_y > 975 && cur_y <= 1280 {
                                                        // 5. [ ← Сохранить и в Меню ] button
                                                        prev_screen = ScreenState::Settings;
                                                        if let Ok(mut s) = screen.write() {
                                                            *s = ScreenState::Menu;
                                                        }
                                                        if let Ok(mut v) = vib.lock() {
                                                            v.pulse_scaled(30, 35, global_v);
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
                                                        calendar::CalendarTouchOutcome::BackToMenu => {
                                                            prev_screen = ScreenState::Calendar;
                                                            if let Ok(mut s) = screen.write() {
                                                                *s = ScreenState::Menu;
                                                            }
                                                            if let Ok(mut v) = vib.lock() {
                                                                v.pulse_scaled(30, 35, global_v);
                                                            }
                                                            changed = true;
                                                        }
                                                        calendar::CalendarTouchOutcome::Stay => {}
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
            .args(["-C", "/dev/tty1", "zed-mono-32m"])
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
        print!("\x1b[?1049h\x1b[?25l\x1b[2J\x1b[H");
        stdout().flush().ok();
        RawTerminal
    }
}

impl Drop for RawTerminal {
    fn drop(&mut self) {
        exit_sleep_power_state();
        let _ = fs::write("/sys/devices/system/cpu/cpufreq/policy0/scaling_max_freq", "998400\n");
        print!("\x1b[?25h\x1b[?1049l\x1b[0m\r\n");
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
            (45, 40)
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
    has_input_permission: bool,
    can_write_bl: bool,
) -> String {
    let now = Local::now();
    let time_str = now.format("%H:%M").to_string();
    let date_str = now.format("%A, %d %B %Y").to_string();

    let is_charging = bat.is_charging;
    let time_estimate_str = estimate_time_string(bat, smoothed_current);

    let (bat_color, icon) = if is_charging {
        ("\x1b[1;32m", "⚡") // Green charging
    } else if bat.capacity <= 15 {
        ("\x1b[1;31m", "🪫") // Red critical
    } else if bat.capacity <= 30 {
        ("\x1b[1;33m", "🔋") // Yellow low
    } else {
        ("\x1b[1;32m", "🔋") // Green normal
    };

    let bar_width = cols.saturating_sub(10).clamp(16, 34);
    let bar = render_progress_bar(bat.capacity, bar_width);
    let bright_bar = render_progress_bar(brightness_pct, bar_width);
    let (big_digits, clock_width) = render_big_time(&time_str);

    let mut buf = String::with_capacity(4096);
    buf.push_str("\x1b[H"); // Cursor home

    let fixed_lines = 19;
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

    let bat_text = format!("{} Батарея: {}% [{}]", icon, bat.capacity, status_text);
    let bat_vis_len = bat_text.chars().count();
    let centered_bat = center_text(
        &format!("{} Батарея: {}{}% \x1b[1;37m[{}]\x1b[0m", icon, bat_color, bat.capacity, status_text),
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
            format!("Ток зарядки: +{:.0}мА  •  {:.2}V  •  {:.1}°C", current_ma, v, t)
        } else {
            format!("Расход тока: {:.0}мА  •  {:.2}V  •  {:.1}°C", current_ma, v, t)
        };
        let centered_vt = center_text(&vt_str, vt_str.chars().count(), cols);
        let _ = writeln!(buf, "\x1b[2;37m{}\x1b[0m\x1b[K\r", centered_vt);
    } else {
        let _ = writeln!(buf, "\x1b[K\r");
    }

    // Brightness Section
    let _ = writeln!(buf, "\x1b[1;36m{}\x1b[0m\x1b[K\r", border_thin);

    let perm_hint = if !has_input_permission || !can_write_bl {
        " (Vol [+][-])"
    } else {
        " [Громкость +/-]"
    };

    let bright_text = format!("☀️ Яркость: {}%{}", brightness_pct, perm_hint);
    let bright_vis_len = bright_text.chars().count();
    let centered_bright = center_text(
        &format!("☀️ Яркость: \x1b[1;33m{}%\x1b[0m\x1b[2;37m{}\x1b[0m", brightness_pct, perm_hint),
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

    // Pad above footer
    for _ in 0..pad_bot {
        let _ = writeln!(buf, "\x1b[K\r");
    }

    // Footer
    let hint = "[ Сенсорная кнопка Меню | 'q' - выход ]";
    let centered_hint = center_text(hint, hint.chars().count(), cols);
    let _ = writeln!(buf, "\x1b[2;37m{}\x1b[0m\x1b[K\r", centered_hint);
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
) -> [String; 9] {
    let mut lines = [
        String::new(), String::new(), String::new(),
        String::new(), String::new(), String::new(),
        String::new(), String::new(), String::new(),
    ];

    // Top border
    lines[0] = format!("{}┌──────────────────┐\x1b[0m", border_color);

    // Title row
    let t_vis = title.chars().count();
    let tag_vis = tag.chars().count();
    let title_line = if tag.is_empty() {
        let sp = 18usize.saturating_sub(1 + t_vis);
        format!(
            "{}│\x1b[0m {}{}{}{}│\x1b[0m",
            border_color,
            title_color,
            title,
            " ".repeat(sp),
            border_color
        )
    } else {
        let sp = 18usize.saturating_sub(2 + t_vis + tag_vis);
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
        let pad = 18usize.saturating_sub(vis) / 2;
        let rpad = 18usize.saturating_sub(vis + pad);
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
    lines[5] = centered("", "");
    lines[6] = centered(status, "\x1b[1;32m");
    lines[7] = centered("", "");
    lines[8] = format!("{}└──────────────────┘\x1b[0m", border_color);

    lines
}

fn card_for_function(func: TileFunction) -> [String; 9] {
    match func {
        TileFunction::Screensaver => make_card_lines(
            "заставка", "□", "", "ЭКРАН", "[Активно]",
            "\x1b[1;36m", "\x1b[1;37m",
        ),
        TileFunction::Calendar => make_card_lines(
            "календарь", "", "", "СКОРО", "",
            "\x1b[1;34m", "\x1b[1;37m",
        ),
        TileFunction::Settings => make_card_lines(
            "настройки", "⚙", "[ ⚙ ]", "СИСТЕМА", "",
            "\x1b[1;33m", "\x1b[1;37m",
        ),
        TileFunction::Empty => make_card_lines(
            "пусто", "", "", "-", "",
            "\x1b[2;37m", "\x1b[2;37m",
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
        ("\x1b[1;31m", "🪫")
    } else if bat.capacity <= 30 {
        ("\x1b[1;33m", "🔋")
    } else {
        ("\x1b[1;32m", "🔋")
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

    // Row 1 of cards (lines 5..13)
    for i in 0..9 {
        let _ = writeln!(buf, " {}   {}\x1b[K\r", c0[i], c1[i]);
    }
    let _ = writeln!(buf, "\x1b[K\r"); // Gap line 14

    // Row 2 of cards (lines 15..23)
    for i in 0..9 {
        let _ = writeln!(buf, " {}   {}\x1b[K\r", c2[i], c3[i]);
    }
    let _ = writeln!(buf, "\x1b[K\r"); // Gap line 24

    // Row 3 of cards (lines 25..33)
    for i in 0..9 {
        let _ = writeln!(buf, " {}   {}\x1b[K\r", c4[i], c5[i]);
    }
    let _ = writeln!(buf, "\x1b[K\r"); // Blank line 34

    // 3. Footer Section (Battery Progress Bar as drawn)
    let _ = writeln!(buf, "\x1b[1;36m{}\x1b[0m\x1b[K\r", border_thin); // Line 35

    let bar_width = cols.saturating_sub(14).clamp(16, 28);
    let bar = render_progress_bar(bat.capacity, bar_width);
    let bar_display = format!("[{}]", bar);
    let centered_bar = center_text(&format!("{}[{}]\x1b[0m", bat_color, bar), bar_display.chars().count(), cols);
    let _ = writeln!(buf, "{}\x1b[K\r", centered_bar); // Line 36

    let hint = "[ Сенсорная кнопка Меню | Тап по плитке ]";
    let centered_hint = center_text(hint, hint.chars().count(), cols);
    let _ = writeln!(buf, "\x1b[2;37m{}\x1b[0m\x1b[K\r", centered_hint); // Line 37

    let _ = write!(buf, "\x1b[1;36m{}\x1b[0m\x1b[K\r", border_h); // Line 38 (NO NEWLINE on last row!)

    buf
}

// =========================================================================
// SETTINGS VIEW (Interactive configuration: Haptics, Startup, Tile Mapping)
// =========================================================================
fn render_settings(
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
        ("\x1b[1;31m", "🪫")
    } else if bat.capacity <= 30 {
        ("\x1b[1;33m", "🔋")
    } else {
        ("\x1b[1;32m", "🔋")
    };

    let mut buf = String::with_capacity(4096);
    buf.push_str("\x1b[H"); // Cursor home

    let border_h = "═".repeat(cols);
    let border_thin = "─".repeat(cols);

    // Line 1: Header top border
    let _ = writeln!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_h);

    // Line 2: Status bar (Time + Battery)
    let left_header = format!(" \x1b[1;37m{}\x1b[0m  \x1b[1;33m{}\x1b[0m", time_short, compact_time_left);
    let right_header = format!("{}{}% {}\x1b[0m ", bat_color, bat.capacity, icon);
    let left_vis = strip_ansi_len(&left_header);
    let right_vis = strip_ansi_len(&right_header) + 2;
    let spaces = cols.saturating_sub(left_vis + right_vis);
    let _ = writeln!(buf, "{}{}{}\x1b[K\r", left_header, " ".repeat(spaces), right_header);

    // Line 3: Separator
    let _ = writeln!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_thin);

    // Line 4: Title
    let title = "⚙  НАСТРОЙКИ СИСТЕМЫ";
    let title_centered = center_text(&format!("\x1b[1;33m{}\x1b[0m", title), title.chars().count(), cols);
    let _ = writeln!(buf, "{}\x1b[K\r", title_centered);

    // Line 5: Thick separator
    let _ = writeln!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_h);

    // Helper for 2-column 3-line boxed toggle buttons (each 20 chars wide)
    let make_pair_box = |active: bool, color_on: &str, label: &str| -> (String, String, String) {
        let color = if active { color_on } else { "\x1b[2;37m" };
        let marker = if active { "●" } else { "○" };
        let text = format!("{} {}", marker, label);
        let vis = text.chars().count();
        let left_pad = 18usize.saturating_sub(vis) / 2;
        let right_pad = 18usize.saturating_sub(vis + left_pad);
        let top = format!("{}┌──────────────────┐\x1b[0m", color);
        let mid = format!(
            "{}│{}{}{}{}│\x1b[0m",
            color,
            " ".repeat(left_pad),
            text,
            " ".repeat(right_pad),
            color
        );
        let bot = format!("{}└──────────────────┘\x1b[0m", color);
        (top, mid, bot)
    };

    // Line 6: Section 1 Header
    let _ = writeln!(buf, " \x1b[1;36m▶ 1. ВИБРООТКЛИК:\x1b[0m\x1b[K\r");

    // Lines 7..9: Boxed ON / OFF buttons
    let (v_on_t, v_on_m, v_on_b) = make_pair_box(cfg.vibration_enabled, "\x1b[1;32m", "ВКЛ");
    let (v_off_t, v_off_m, v_off_b) = make_pair_box(!cfg.vibration_enabled, "\x1b[1;31m", "ВЫКЛ");
    let _ = writeln!(buf, " {}   {}\x1b[K\r", v_on_t, v_off_t);
    let _ = writeln!(buf, " {}   {}\x1b[K\r", v_on_m, v_off_m);
    let _ = writeln!(buf, " {}   {}\x1b[K\r", v_on_b, v_off_b);

    // Line 10: Section 2 Header
    let _ = writeln!(buf, " \x1b[1;36m▶ 2. СТАРТОВЫЙ ЭКРАН:\x1b[0m\x1b[K\r");

    // Lines 11..13: Boxed Initial Screen buttons
    let (s_scr_t, s_scr_m, s_scr_b) = make_pair_box(cfg.initial_screen != ScreenState::Menu, "\x1b[1;32m", "Заставка");
    let (s_men_t, s_men_m, s_men_b) = make_pair_box(cfg.initial_screen == ScreenState::Menu, "\x1b[1;32m", "Меню");
    let _ = writeln!(buf, " {}   {}\x1b[K\r", s_scr_t, s_men_t);
    let _ = writeln!(buf, " {}   {}\x1b[K\r", s_scr_m, s_men_m);
    let _ = writeln!(buf, " {}   {}\x1b[K\r", s_scr_b, s_men_b);

    // Line 14: Section 3 Header (Sleep Timeout)
    let _ = writeln!(buf, " \x1b[1;36m▶ 3. АВТОСОН (ТАЙМАУТ):\x1b[0m\x1b[K\r");

    // Lines 15..17: Boxed 5-way timeout selector (1м, 5м, 10м, 30м, Выкл)
    let make_timeout_box = |active: bool, label: &str, inner_w: usize| -> (String, String, String) {
        let color = if active { "\x1b[1;32m" } else { "\x1b[2;37m" };
        let marker = if active { "●" } else { " " };
        let text = format!("{}{}", marker, label);
        let vis = text.chars().count();
        let pad_r = inner_w.saturating_sub(vis);
        let top = format!("{}┌{}┐\x1b[0m", color, "─".repeat(inner_w));
        let mid = format!("{}│{}{}│\x1b[0m", color, text, " ".repeat(pad_r));
        let bot = format!("{}└{}┘\x1b[0m", color, "─".repeat(inner_w));
        (top, mid, bot)
    };
    let (t1_t, t1_m, t1_b) = make_timeout_box(cfg.sleep_timeout_mins == 1, "1м", 5);
    let (t5_t, t5_m, t5_b) = make_timeout_box(cfg.sleep_timeout_mins == 5, "5м", 5);
    let (t10_t, t10_m, t10_b) = make_timeout_box(cfg.sleep_timeout_mins == 10, "10м", 5);
    let (t30_t, t30_m, t30_b) = make_timeout_box(cfg.sleep_timeout_mins == 30, "30м", 5);
    let (tn_t, tn_m, tn_b) = make_timeout_box(cfg.sleep_timeout_mins == 0, "Выкл", 6);
    let _ = writeln!(buf, "  {} {} {} {} {}\x1b[K\r", t1_t, t5_t, t10_t, t30_t, tn_t);
    let _ = writeln!(buf, "  {} {} {} {} {}\x1b[K\r", t1_m, t5_m, t10_m, t30_m, tn_m);
    let _ = writeln!(buf, "  {} {} {} {} {}\x1b[K\r", t1_b, t5_b, t10_b, t30_b, tn_b);

    // Line 18: Separator
    let _ = writeln!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_thin);

    // Line 19: Section 4 Header
    let _ = writeln!(buf, " \x1b[1;36m▶ 4. ПЛИТКИ МЕНЮ (тап меняет):\x1b[0m\x1b[K\r");

    // Tiles display helper: 20 chars wide box
    let make_tile_btn = |num: usize, func: TileFunction| -> (String, String, String) {
        let color = match func {
            TileFunction::Screensaver => "\x1b[1;36m",
            TileFunction::Calendar => "\x1b[1;34m",
            TileFunction::Settings => "\x1b[1;33m",
            TileFunction::Empty => "\x1b[2;37m",
        };
        let top = format!("{}┌──────────────────┐\x1b[0m", color);
        let name = func.label();
        let name_vis = name.chars().count();
        let pad = 12usize.saturating_sub(name_vis);
        let mid = format!("{}│\x1b[0m \x1b[1;37m{}. {}{}\x1b[0m{}│\x1b[0m", color, num, name, " ".repeat(pad), color);
        let bot = format!("{}└──────────────────┘\x1b[0m", color);
        (top, mid, bot)
    };

    let (t0_top, t0_mid, t0_bot) = make_tile_btn(1, cfg.tiles[0]);
    let (t1_top, t1_mid, t1_bot) = make_tile_btn(2, cfg.tiles[1]);
    let (t2_top, t2_mid, t2_bot) = make_tile_btn(3, cfg.tiles[2]);
    let (t3_top, t3_mid, t3_bot) = make_tile_btn(4, cfg.tiles[3]);
    let (t4_top, t4_mid, t4_bot) = make_tile_btn(5, cfg.tiles[4]);
    let (t5_top, t5_mid, t5_bot) = make_tile_btn(6, cfg.tiles[5]);

    // Lines 20..22: Row 1 of tiles
    let _ = writeln!(buf, " {}   {}\x1b[K\r", t0_top, t1_top);
    let _ = writeln!(buf, " {}   {}\x1b[K\r", t0_mid, t1_mid);
    let _ = writeln!(buf, " {}   {}\x1b[K\r", t0_bot, t1_bot);
    let _ = writeln!(buf, "\x1b[K\r"); // Line 23

    // Lines 24..26: Row 2 of tiles
    let _ = writeln!(buf, " {}   {}\x1b[K\r", t2_top, t3_top);
    let _ = writeln!(buf, " {}   {}\x1b[K\r", t2_mid, t3_mid);
    let _ = writeln!(buf, " {}   {}\x1b[K\r", t2_bot, t3_bot);
    let _ = writeln!(buf, "\x1b[K\r"); // Line 27

    // Lines 28..30: Row 3 of tiles
    let _ = writeln!(buf, " {}   {}\x1b[K\r", t4_top, t5_top);
    let _ = writeln!(buf, " {}   {}\x1b[K\r", t4_mid, t5_mid);
    let _ = writeln!(buf, " {}   {}\x1b[K\r", t4_bot, t5_bot);

    // Line 31: Separator
    let _ = writeln!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_thin);

    // Lines 32..34: Back button
    let back_top = " \x1b[1;32m┌─────────────────────────────────────────┐\x1b[0m";
    let back_mid = " \x1b[1;32m│         [ ← Сохранить и в Меню ]        │\x1b[0m";
    let back_bot = " \x1b[1;32m└─────────────────────────────────────────┘\x1b[0m";
    let _ = writeln!(buf, "{}\x1b[K\r", back_top);
    let _ = writeln!(buf, "{}\x1b[K\r", back_mid);
    let _ = writeln!(buf, "{}\x1b[K\r", back_bot);

    // Line 35: Padding
    let _ = writeln!(buf, "\x1b[K\r");

    // Line 36: Bottom hint
    let hint = "[ Кнопка «Назад» для возврата ]";
    let centered_hint = center_text(hint, hint.chars().count(), cols);
    let _ = writeln!(buf, "\x1b[2;37m{}\x1b[0m\x1b[K\r", centered_hint);

    // Line 37: Bottom border (NO NEWLINE!)
    let _ = write!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_h);

    buf
}

// =========================================================================
// MAIN RUNTIME LOOP
// =========================================================================
fn main() {
    let _raw = RawTerminal::enter();
    apply_cpu_optimizations();

    let config = Arc::new(RwLock::new(AppConfig::load()));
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

    let has_input_permission = spawn_input_listener(
        Arc::clone(&backlight),
        Arc::clone(&vibrator),
        Arc::clone(&screen_state),
        Arc::clone(&wakeup),
        Arc::clone(&config),
        Arc::clone(&is_sleeping),
        Arc::clone(&last_activity),
        Arc::clone(&calendar),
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
            StdinAction::Exit => break,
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
            ScreenState::Screensaver => render_screensaver(
                cols,
                rows,
                &bat,
                smoothed_current,
                brightness_pct,
                has_input_permission,
                can_write_bl,
            ),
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
                )
            }
            ScreenState::Calendar => {
                if let Ok(cal) = calendar.lock() {
                    calendar::render_calendar(cols, rows, &bat, smoothed_current, &cal)
                } else {
                    String::new()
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

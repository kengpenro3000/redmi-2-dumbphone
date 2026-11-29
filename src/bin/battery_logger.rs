use chrono::Local;
use std::collections::HashMap;
use std::env;
use std::fs::{self, OpenOptions};
use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::Duration;

const DEFAULT_LOG_PATH: &str = "/home/keng/battery_log.csv";
const DEFAULT_INTERVAL_SECS: u64 = 60;
const BATTERY_CAPACITY_MAH: f64 = 2200.0;

struct BatterySample {
    timestamp: String,
    state: &'static str,
    capacity: i64,
    status: String,
    current_ma: f64,
    voltage_mv: f64,
    power_mw: f64,
    temp_c: f64,
}

fn read_sysfs_str(path: &Path) -> Option<String> {
    fs::read_to_string(path).ok().map(|s| s.trim().to_string())
}

fn read_sysfs_i64(path: &Path) -> Option<i64> {
    read_sysfs_str(path)?.parse::<i64>().ok()
}

fn resolve_battery_path() -> PathBuf {
    let preferred = Path::new("/sys/class/power_supply/smb1360-battery");
    if preferred.exists() {
        return preferred.to_path_buf();
    }
    if let Ok(entries) = fs::read_dir("/sys/class/power_supply") {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.join("capacity").exists() && p.join("status").exists() {
                return p;
            }
        }
    }
    preferred.to_path_buf()
}

/// Detect whether the phone is in sleep ("сон") or awake ("бодорствование")
/// by inspecting backlight brightness and framebuffer blanking state.
fn detect_phone_state() -> &'static str {
    if let Ok(entries) = fs::read_dir("/sys/class/backlight") {
        let mut saw_backlight = false;
        let mut any_lit = false;
        for entry in entries.flatten() {
            let b_path = entry.path().join("brightness");
            if let Some(val) = read_sysfs_i64(&b_path) {
                saw_backlight = true;
                if val > 0 {
                    any_lit = true;
                    break;
                }
            }
        }
        if saw_backlight {
            return if any_lit { "бодорствование" } else { "сон" };
        }
    }

    if let Some(blank) = read_sysfs_i64(Path::new("/sys/class/graphics/fb0/blank")) {
        if blank != 0 {
            return "сон";
        }
    }
    "бодорствование"
}

fn sample_battery(bat_dir: &Path) -> BatterySample {
    let timestamp = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    let state = detect_phone_state();
    let capacity = read_sysfs_i64(&bat_dir.join("capacity")).unwrap_or(0);
    let status = read_sysfs_str(&bat_dir.join("status")).unwrap_or_else(|| "Unknown".to_string());
    let current_ua = read_sysfs_i64(&bat_dir.join("current_now")).unwrap_or(0) as f64;
    let voltage_uv = read_sysfs_i64(&bat_dir.join("voltage_now")).unwrap_or(0) as f64;
    let temp_tenth = read_sysfs_i64(&bat_dir.join("temp")).unwrap_or(0) as f64;

    let current_ma = current_ua / 1000.0;
    let voltage_mv = voltage_uv / 1000.0;
    let power_mw = (current_ma.abs() * voltage_mv) / 1000.0;
    let temp_c = temp_tenth / 10.0;

    BatterySample {
        timestamp,
        state,
        capacity,
        status,
        current_ma,
        voltage_mv,
        power_mw,
        temp_c,
    }
}

fn append_csv_row(log_path: &Path, sample: &BatterySample) -> std::io::Result<()> {
    if let Some(parent) = log_path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }

    let needs_header = fs::metadata(log_path).map(|m| m.len() == 0).unwrap_or(true);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(log_path)?;

    if needs_header {
        writeln!(
            file,
            "timestamp,state,capacity_pct,status,current_ma,voltage_mv,power_mw,temp_c"
        )?;
    }

    writeln!(
        file,
        "{},{},{},{},{:.1},{:.1},{:.1},{:.1}",
        sample.timestamp,
        sample.state,
        sample.capacity,
        sample.status,
        sample.current_ma,
        sample.voltage_mv,
        sample.power_mw,
        sample.temp_c
    )?;
    file.flush()
}

#[derive(Default)]
struct StateStats {
    total_samples: usize,
    discharging_samples: usize,
    sum_abs_current_ma: f64,
    sum_power_mw: f64,
    min_cap: Option<i64>,
    max_cap: Option<i64>,
}

fn print_report(log_path: &Path) {
    let file = match fs::File::open(log_path) {
        Ok(f) => f,
        Err(e) => {
            eprintln!("Не удалось открыть лог {}: {}", log_path.display(), e);
            return;
        }
    };

    let reader = BufReader::new(file);
    let mut stats: HashMap<String, StateStats> = HashMap::new();
    let mut first_ts: Option<String> = None;
    let mut last_ts: Option<String> = None;
    let mut total_rows = 0usize;

    for (idx, line_res) in reader.lines().enumerate() {
        let line = match line_res {
            Ok(l) => l,
            Err(_) => continue,
        };
        if idx == 0 && line.starts_with("timestamp,") {
            continue;
        }
        let cols: Vec<&str> = line.split(',').collect();
        if cols.len() < 7 {
            continue;
        }
        let ts = cols[0].to_string();
        let state = cols[1].to_string();
        let cap: i64 = cols[2].parse().unwrap_or(0);
        let status = cols[3];
        let current_ma: f64 = cols[4].parse().unwrap_or(0.0);
        let power_mw: f64 = cols[6].parse().unwrap_or(0.0);

        if first_ts.is_none() {
            first_ts = Some(ts.clone());
        }
        last_ts = Some(ts);
        total_rows += 1;

        let entry = stats.entry(state).or_default();
        entry.total_samples += 1;
        entry.min_cap = Some(entry.min_cap.map_or(cap, |m| m.min(cap)));
        entry.max_cap = Some(entry.max_cap.map_or(cap, |m| m.max(cap)));

        if status.eq_ignore_ascii_case("Discharging") {
            entry.discharging_samples += 1;
            entry.sum_abs_current_ma += current_ma.abs();
            entry.sum_power_mw += power_mw;
        }
    }

    if total_rows == 0 {
        println!("Лог {} пуст.", log_path.display());
        return;
    }

    println!("=== Отчёт по расходу батареи ===");
    println!("Файл: {}", log_path.display());
    println!(
        "Период: {} .. {} (записей: {})",
        first_ts.as_deref().unwrap_or("-"),
        last_ts.as_deref().unwrap_or("-"),
        total_rows
    );

    for state_name in ["сон", "бодорствование"] {
        if let Some(st) = stats.get(state_name) {
            println!("\n[{}]", state_name);
            println!("  Всего замеров: {} (при разряде: {})", st.total_samples, st.discharging_samples);
            if let (Some(min_c), Some(max_c)) = (st.min_cap, st.max_cap) {
                println!("  Диапазон заряда: {}% .. {}%", min_c, max_c);
            }
            if st.discharging_samples > 0 {
                let avg_ma = st.sum_abs_current_ma / st.discharging_samples as f64;
                let avg_mw = st.sum_power_mw / st.discharging_samples as f64;
                println!("  Средний ток разряда: {:.1} мА ({:.1} мВт)", avg_ma, avg_mw);
                if avg_ma > 1.0 {
                    let est_hours = BATTERY_CAPACITY_MAH / avg_ma;
                    println!(
                        "  Оценка автономности (при 2200 мАч): ~{:.1} ч",
                        est_hours
                    );
                }
            } else {
                println!("  Замеров при разряде (без USB/зарядки) пока нет.");
            }
        }
    }
}

fn main() {
    let args: Vec<String> = env::args().collect();
    let mut log_path = PathBuf::from(DEFAULT_LOG_PATH);
    let mut interval_secs = DEFAULT_INTERVAL_SECS;
    let mut once = false;
    let mut report = false;

    let mut i = 1;
    while i < args.len() {
        match args[i].as_str() {
            "--log" if i + 1 < args.len() => {
                log_path = PathBuf::from(&args[i + 1]);
                i += 2;
            }
            "--interval" if i + 1 < args.len() => {
                interval_secs = args[i + 1].parse().unwrap_or(DEFAULT_INTERVAL_SECS).max(1);
                i += 2;
            }
            "--once" => {
                once = true;
                i += 1;
            }
            "--report" | "--summary" => {
                report = true;
                i += 1;
            }
            "--help" | "-h" => {
                println!("Использование: battery_logger [--log PATH] [--interval SECS] [--once] [--report]");
                return;
            }
            _ => {
                i += 1;
            }
        }
    }

    if report {
        print_report(&log_path);
        return;
    }

    let bat_path = resolve_battery_path();
    loop {
        let sample = sample_battery(&bat_path);
        if let Err(e) = append_csv_row(&log_path, &sample) {
            eprintln!("Ошибка записи в {}: {}", log_path.display(), e);
        }
        if once {
            break;
        }
        thread::sleep(Duration::from_secs(interval_secs));
    }
}

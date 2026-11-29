use crate::{center_text, estimate_compact_time_string, strip_ansi_len, BatteryInfo};
use chrono::{Datelike, Local, NaiveDate};
use std::fmt::Write as FmtWrite;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Recurrence {
    None,
    Daily,
    Weekly,
    Yearly,
}

impl Recurrence {
    pub fn as_str(&self) -> &'static str {
        match self {
            Recurrence::None => "none",
            Recurrence::Daily => "daily",
            Recurrence::Weekly => "weekly",
            Recurrence::Yearly => "yearly",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "daily" => Recurrence::Daily,
            "weekly" => Recurrence::Weekly,
            "yearly" => Recurrence::Yearly,
            _ => Recurrence::None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct CalendarEvent {
    pub id: u64,
    pub date: NaiveDate,
    pub hour: u8,
    pub minute: u8,
    pub recur: Recurrence,
    pub done: bool,
    pub title: String,
}

#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum CalendarMode {
    MonthAndDay,
    AddEvent,
}

pub enum CalendarTouchOutcome {
    Stay,
    Changed,
    BackToMenu,
}

pub struct CalendarState {
    pub mode: CalendarMode,
    pub view_year: i32,
    pub view_month: u32,
    pub selected_date: NaiveDate,
    pub events: Vec<CalendarEvent>,
    pub next_id: u64,
    pub draft_hour: u8,
    pub draft_minute: u8,
    pub draft_recur: Recurrence,
    pub draft_title: String,
}

fn get_calendar_path() -> PathBuf {
    if Path::new("/home/keng").exists() {
        let p = PathBuf::from("/home/keng/.config/phone-dashboard/calendar.tsv");
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        return p;
    }
    if let Ok(home) = std::env::var("HOME") {
        let p = PathBuf::from(home).join(".config/phone-dashboard/calendar.tsv");
        if let Some(parent) = p.parent() {
            let _ = fs::create_dir_all(parent);
        }
        return p;
    }
    PathBuf::from("/tmp/phone-dashboard-calendar.tsv")
}

impl CalendarState {
    pub fn load() -> Self {
        let today = Local::now().date_naive();
        let mut events = Vec::new();
        let mut max_id = 0u64;

        let path = get_calendar_path();
        if let Ok(content) = fs::read_to_string(&path) {
            for line in content.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                let cols: Vec<&str> = line.split('\t').collect();
                if cols.len() < 6 {
                    continue;
                }
                let id: u64 = cols[0].parse().unwrap_or(0);
                let Ok(date) = NaiveDate::parse_from_str(cols[1], "%Y-%m-%d") else {
                    continue;
                };
                let hm: Vec<&str> = cols[2].split(':').collect();
                let hour: u8 = hm.first().and_then(|s| s.parse().ok()).unwrap_or(9).min(23);
                let minute: u8 = hm.get(1).and_then(|s| s.parse().ok()).unwrap_or(0).min(59);
                let recur = Recurrence::from_str(cols[3]);
                let done = cols[4] == "1";
                let title = cols[5].to_string();
                if id > max_id {
                    max_id = id;
                }
                events.push(CalendarEvent {
                    id,
                    date,
                    hour,
                    minute,
                    recur,
                    done,
                    title,
                });
            }
        }

        Self {
            mode: CalendarMode::MonthAndDay,
            view_year: today.year(),
            view_month: today.month(),
            selected_date: today,
            events,
            next_id: max_id + 1,
            draft_hour: 9,
            draft_minute: 0,
            draft_recur: Recurrence::None,
            draft_title: "Задача".to_string(),
        }
    }

    pub fn save(&self) {
        let path = get_calendar_path();
        let mut out = String::new();
        for ev in &self.events {
            let clean_title = ev.title.replace(['\t', '\n', '\r'], " ");
            let _ = writeln!(
                out,
                "{}\t{}\t{:02}:{:02}\t{}\t{}\t{}",
                ev.id,
                ev.date.format("%Y-%m-%d"),
                ev.hour,
                ev.minute,
                ev.recur.as_str(),
                if ev.done { 1 } else { 0 },
                clean_title
            );
        }
        let _ = fs::write(path, out);
    }

    pub fn matches_date(ev: &CalendarEvent, date: NaiveDate) -> bool {
        if date < ev.date {
            return false;
        }
        match ev.recur {
            Recurrence::None => ev.date == date,
            Recurrence::Daily => true,
            Recurrence::Weekly => ev.date.weekday() == date.weekday(),
            Recurrence::Yearly => ev.date.month() == date.month() && ev.date.day() == date.day(),
        }
    }

    pub fn events_for_date(&self, date: NaiveDate) -> Vec<&CalendarEvent> {
        let mut list: Vec<&CalendarEvent> = self
            .events
            .iter()
            .filter(|ev| Self::matches_date(ev, date))
            .collect();
        list.sort_by_key(|ev| (ev.hour, ev.minute, ev.id));
        list
    }

    pub fn day_markers(&self, date: NaiveDate) -> (bool, bool) {
        let mut has_any = false;
        let mut has_yearly = false;
        for ev in &self.events {
            if Self::matches_date(ev, date) {
                has_any = true;
                if ev.recur == Recurrence::Yearly {
                    has_yearly = true;
                    break;
                }
            }
        }
        (has_any, has_yearly)
    }

    pub fn prev_month(&mut self) {
        if self.view_month == 1 {
            self.view_month = 12;
            self.view_year -= 1;
        } else {
            self.view_month -= 1;
        }
        let max_d = days_in_month(self.view_year, self.view_month);
        let d = self.selected_date.day().min(max_d);
        if let Some(nd) = NaiveDate::from_ymd_opt(self.view_year, self.view_month, d) {
            self.selected_date = nd;
        }
    }

    pub fn next_month(&mut self) {
        if self.view_month == 12 {
            self.view_month = 1;
            self.view_year += 1;
        } else {
            self.view_month += 1;
        }
        let max_d = days_in_month(self.view_year, self.view_month);
        let d = self.selected_date.day().min(max_d);
        if let Some(nd) = NaiveDate::from_ymd_opt(self.view_year, self.view_month, d) {
            self.selected_date = nd;
        }
    }

    pub fn jump_today(&mut self) {
        let today = Local::now().date_naive();
        self.view_year = today.year();
        self.view_month = today.month();
        self.selected_date = today;
    }

    pub fn open_add_event(&mut self) {
        self.draft_hour = 9;
        self.draft_minute = 0;
        self.draft_recur = Recurrence::None;
        self.draft_title = "Задача".to_string();
        self.mode = CalendarMode::AddEvent;
    }

    pub fn save_draft(&mut self) {
        let title = if self.draft_title.trim().is_empty() {
            if self.draft_recur == Recurrence::Yearly {
                "День рождения".to_string()
            } else {
                "Задача".to_string()
            }
        } else {
            self.draft_title.trim().to_string()
        };
        let ev = CalendarEvent {
            id: self.next_id,
            date: self.selected_date,
            hour: self.draft_hour,
            minute: self.draft_minute,
            recur: self.draft_recur,
            done: false,
            title,
        };
        self.next_id += 1;
        self.events.push(ev);
        self.save();
        self.mode = CalendarMode::MonthAndDay;
    }

    pub fn toggle_done(&mut self, id: u64) {
        if let Some(ev) = self.events.iter_mut().find(|e| e.id == id) {
            ev.done = !ev.done;
        }
        self.save();
    }

    pub fn delete_event(&mut self, id: u64) {
        self.events.retain(|e| e.id != id);
        self.save();
    }
}

fn days_in_month(year: i32, month: u32) -> u32 {
    let next = if month == 12 {
        NaiveDate::from_ymd_opt(year + 1, 1, 1)
    } else {
        NaiveDate::from_ymd_opt(year, month + 1, 1)
    };
    next.and_then(|d| d.pred_opt()).map(|d| d.day()).unwrap_or(30)
}

fn month_name_ru(month: u32) -> &'static str {
    match month {
        1 => "ЯНВАРЬ",
        2 => "ФЕВРАЛЬ",
        3 => "МАРТ",
        4 => "АПРЕЛЬ",
        5 => "МАЙ",
        6 => "ИЮНЬ",
        7 => "ИЮЛЬ",
        8 => "АВГУСТ",
        9 => "СЕНТЯБРЬ",
        10 => "ОКТЯБРЬ",
        11 => "НОЯБРЬ",
        12 => "ДЕКАБРЬ",
        _ => "",
    }
}

fn weekday_short_ru(wd: chrono::Weekday) -> &'static str {
    match wd {
        chrono::Weekday::Mon => "Пн",
        chrono::Weekday::Tue => "Вт",
        chrono::Weekday::Wed => "Ср",
        chrono::Weekday::Thu => "Чт",
        chrono::Weekday::Fri => "Пт",
        chrono::Weekday::Sat => "Сб",
        chrono::Weekday::Sun => "Вс",
    }
}

const KB_ROWS: [&[&str]; 3] = [
    &["й", "ц", "у", "к", "е", "н", "г", "ш", "щ", "з", "х"],
    &["ф", "ы", "в", "а", "п", "р", "о", "л", "д", "ж", "э"],
    &["я", "ч", "с", "м", "и", "т", "ь", "б", "ю", ".", "⌫"],
];

pub fn handle_calendar_touch(cur_x: i32, cur_y: i32, cal: &mut CalendarState) -> CalendarTouchOutcome {
    match cal.mode {
        CalendarMode::MonthAndDay => handle_month_touch(cur_x, cur_y, cal),
        CalendarMode::AddEvent => handle_add_touch(cur_x, cur_y, cal),
    }
}

fn handle_month_touch(cur_x: i32, cur_y: i32, cal: &mut CalendarState) -> CalendarTouchOutcome {
    // Row 3 (y: 90..155): Month switcher [ ◀ ]  MONTH YYYY  [ ▶ ]
    if (90..=155).contains(&cur_y) {
        if cur_x < 200 {
            cal.prev_month();
        } else if cur_x > 520 {
            cal.next_month();
        } else {
            cal.jump_today();
        }
        return CalendarTouchOutcome::Changed;
    }

    // Rows 5..10 (y: 160..352): 6x7 day grid
    if (160..=352).contains(&cur_y) {
        let row_idx = ((cur_y - 160) / 32).clamp(0, 5) as u32;
        let col_idx = ((cur_x * 7) / 720).clamp(0, 6) as u32;
        let first_day = NaiveDate::from_ymd_opt(cal.view_year, cal.view_month, 1).unwrap_or(cal.selected_date);
        let offset = first_day.weekday().num_days_from_monday();
        let cell = row_idx * 7 + col_idx;
        let max_d = days_in_month(cal.view_year, cal.view_month);
        if cell >= offset && (cell - offset + 1) <= max_d {
            let day = cell - offset + 1;
            if let Some(nd) = NaiveDate::from_ymd_opt(cal.view_year, cal.view_month, day) {
                cal.selected_date = nd;
                return CalendarTouchOutcome::Changed;
            }
        }
        return CalendarTouchOutcome::Stay;
    }

    // Rows 12..26 (y: 384..864): up to 5 event cards (96px each)
    if (384..=864).contains(&cur_y) {
        let slot = ((cur_y - 384) / 96) as usize;
        let day_events: Vec<u64> = cal.events_for_date(cal.selected_date).iter().map(|e| e.id).collect();
        if let Some(&ev_id) = day_events.get(slot) {
            if cur_x >= 590 {
                cal.delete_event(ev_id);
            } else {
                cal.toggle_done(ev_id);
            }
            return CalendarTouchOutcome::Changed;
        }
        return CalendarTouchOutcome::Stay;
    }

    // Rows 28..31 (y: 880..1040): [ + Задача ] | [ ← В Меню ]
    if (880..=1060).contains(&cur_y) {
        if cur_x < 360 {
            cal.open_add_event();
            return CalendarTouchOutcome::Changed;
        } else {
            return CalendarTouchOutcome::BackToMenu;
        }
    }

    CalendarTouchOutcome::Stay
}

fn handle_add_touch(cur_x: i32, cur_y: i32, cal: &mut CalendarState) -> CalendarTouchOutcome {
    // Rows 5..7 (y: 160..256): Time picker [ - ] HH [ + ] : [ - ] MM [ + ]
    if (160..=256).contains(&cur_y) {
        if cur_x < 150 {
            cal.draft_hour = if cal.draft_hour == 0 { 23 } else { cal.draft_hour - 1 };
        } else if cur_x < 340 {
            cal.draft_hour = (cal.draft_hour + 1) % 24;
        } else if cur_x < 530 {
            cal.draft_minute = if cal.draft_minute < 5 { 55 } else { cal.draft_minute - 5 };
        } else {
            cal.draft_minute = (cal.draft_minute + 5) % 60;
        }
        return CalendarTouchOutcome::Changed;
    }

    // Rows 9..11 (y: 288..384): Recurrence [Разово] [День] [Неделя] [Год 🎂]
    if (288..=384).contains(&cur_y) {
        cal.draft_recur = if cur_x < 180 {
            Recurrence::None
        } else if cur_x < 360 {
            Recurrence::Daily
        } else if cur_x < 540 {
            Recurrence::Weekly
        } else {
            Recurrence::Yearly
        };
        if cal.draft_recur == Recurrence::Yearly && cal.draft_title == "Задача" {
            cal.draft_title = "День рождения".to_string();
        }
        return CalendarTouchOutcome::Changed;
    }

    // Rows 13..15 (y: 416..512): Quick title presets
    if (416..=512).contains(&cur_y) {
        cal.draft_title = if cur_x < 180 {
            "Задача".to_string()
        } else if cur_x < 360 {
            "День рождения".to_string()
        } else if cur_x < 540 {
            "Встреча".to_string()
        } else {
            "Звонок".to_string()
        };
        return CalendarTouchOutcome::Changed;
    }

    // Rows 16..21 (y: 512..704): 3 rows of Russian keys (64px per row)
    if (512..704).contains(&cur_y) {
        let r = ((cur_y - 512) / 64).clamp(0, 2) as usize;
        let c = ((cur_x * 11) / 720).clamp(0, 10) as usize;
        let key = KB_ROWS[r][c];
        if key == "⌫" {
            cal.draft_title.pop();
        } else if cal.draft_title.chars().count() < 24 {
            cal.draft_title.push_str(key);
        }
        return CalendarTouchOutcome::Changed;
    }

    // Rows 22..23 (y: 704..768): [ Пробел ] | [ Очистить ]
    if (704..768).contains(&cur_y) {
        if cur_x < 360 {
            if cal.draft_title.chars().count() < 24 {
                cal.draft_title.push(' ');
            }
        } else {
            cal.draft_title.clear();
        }
        return CalendarTouchOutcome::Changed;
    }

    // Rows 24..27 (y: 768..900): [ ✓ Сохранить ] | [ ✕ Отмена ]
    if (768..=920).contains(&cur_y) {
        if cur_x < 360 {
            cal.save_draft();
        } else {
            cal.mode = CalendarMode::MonthAndDay;
        }
        return CalendarTouchOutcome::Changed;
    }

    CalendarTouchOutcome::Stay
}

fn render_header(buf: &mut String, cols: usize, bat: &BatteryInfo, smoothed_current: f32) {
    let now = Local::now();
    let time_short = now.format("%H:%M").to_string();
    let compact_time_left = estimate_compact_time_string(bat, smoothed_current);
    let (bat_color, icon) = if bat.is_charging {
        ("\x1b[1;32m", "⚡")
    } else if bat.capacity <= 15 {
        ("\x1b[1;31m", "🪫")
    } else if bat.capacity <= 30 {
        ("\x1b[1;33m", "🔋")
    } else {
        ("\x1b[1;32m", "🔋")
    };

    let border_h = "═".repeat(cols);
    let border_thin = "─".repeat(cols);
    let _ = writeln!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_h);
    let left_header = format!(" \x1b[1;37m{}\x1b[0m  \x1b[1;33m{}\x1b[0m", time_short, compact_time_left);
    let right_header = format!("{}{}% {}\x1b[0m ", bat_color, bat.capacity, icon);
    let left_vis = strip_ansi_len(&left_header);
    let right_vis = strip_ansi_len(&right_header) + 2;
    let spaces = cols.saturating_sub(left_vis + right_vis);
    let _ = writeln!(buf, "{}{}{}\x1b[K\r", left_header, " ".repeat(spaces), right_header);
    let _ = writeln!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_thin);
}

pub fn render_calendar(
    cols: usize,
    _rows: usize,
    bat: &BatteryInfo,
    smoothed_current: f32,
    cal: &CalendarState,
) -> String {
    match cal.mode {
        CalendarMode::MonthAndDay => render_month_and_day(cols, bat, smoothed_current, cal),
        CalendarMode::AddEvent => render_add_event(cols, bat, smoothed_current, cal),
    }
}

fn render_month_and_day(
    cols: usize,
    bat: &BatteryInfo,
    smoothed_current: f32,
    cal: &CalendarState,
) -> String {
    let mut buf = String::with_capacity(4096);
    buf.push_str("\x1b[H");
    render_header(&mut buf, cols, bat, smoothed_current);

    let border_h = "═".repeat(cols);
    let border_thin = "─".repeat(cols);

    // Row 3: Month switcher
    let title = format!("{} {}", month_name_ru(cal.view_month), cal.view_year);
    let title_w = title.chars().count();
    let side_pad = cols.saturating_sub(14 + title_w) / 2;
    let _ = writeln!(
        buf,
        " \x1b[1;33m[ ◀ ]\x1b[0m{}\x1b[1;37m{}\x1b[0m{}\x1b[1;33m[ ▶ ]\x1b[0m\x1b[K\r",
        " ".repeat(side_pad),
        title,
        " ".repeat(side_pad)
    );

    // Row 4: Weekday header (6 chars per col, 7 cols = 42 + 1 left margin)
    let _ = writeln!(buf, " \x1b[1;36m  Пн    Вт    Ср    Чт    Пт   \x1b[1;31m Сб    Вс\x1b[0m\x1b[K\r");

    // Rows 5..10: 6x7 day grid
    let today = Local::now().date_naive();
    let first_day = NaiveDate::from_ymd_opt(cal.view_year, cal.view_month, 1).unwrap_or(today);
    let offset = first_day.weekday().num_days_from_monday();
    let max_d = days_in_month(cal.view_year, cal.view_month);

    for row in 0..6u32 {
        let mut line = String::from(" ");
        for col in 0..7u32 {
            let cell = row * 7 + col;
            if cell < offset || (cell - offset + 1) > max_d {
                line.push_str("      ");
                continue;
            }
            let day = cell - offset + 1;
            let d = NaiveDate::from_ymd_opt(cal.view_year, cal.view_month, day).unwrap_or(today);
            let (has_any, has_yearly) = cal.day_markers(d);
            let mark = if has_yearly {
                "*"
            } else if has_any {
                "·"
            } else {
                " "
            };
            let is_sel = d == cal.selected_date;
            let is_today = d == today;

            if is_sel {
                let _ = write!(line, "\x1b[1;30;42m {:2}{} \x1b[0m ", day, mark);
            } else if is_today {
                let _ = write!(line, "\x1b[1;36m[{:2}{}]\x1b[0m", day, mark);
            } else if has_yearly {
                let _ = write!(line, "\x1b[1;35m {:2}{} \x1b[0m ", day, mark);
            } else if has_any {
                let _ = write!(line, "\x1b[1;33m {:2}{} \x1b[0m ", day, mark);
            } else if col >= 5 {
                let _ = write!(line, "\x1b[31m {:2}  \x1b[0m ", day);
            } else {
                let _ = write!(line, "\x1b[37m {:2}  \x1b[0m ", day);
            }
        }
        let _ = writeln!(buf, "{}\x1b[K\r", line);
    }

    // Row 11: Selected day header
    let day_hdr = format!(
        "─ {} ({}) ",
        cal.selected_date.format("%d.%m.%Y"),
        weekday_short_ru(cal.selected_date.weekday())
    );
    let rem = cols.saturating_sub(day_hdr.chars().count());
    let _ = writeln!(buf, "\x1b[1;33m{}{}\x1b[0m\x1b[K\r", day_hdr, "─".repeat(rem));

    // Rows 12..26: 5 event slots (3 lines each)
    let day_events = cal.events_for_date(cal.selected_date);
    for slot in 0..5 {
        if let Some(ev) = day_events.get(slot) {
            let (color, icon) = match ev.recur {
                Recurrence::Yearly => ("\x1b[1;35m", "★"),
                Recurrence::Daily | Recurrence::Weekly => ("\x1b[1;36m", "↻"),
                Recurrence::None => {
                    if ev.done {
                        ("\x1b[2;32m", "✓")
                    } else {
                        ("\x1b[1;37m", " ")
                    }
                }
            };
            let text_raw = format!("[{}] {:02}:{:02} {}", icon, ev.hour, ev.minute, ev.title);
            let truncated: String = text_raw.chars().take(33).collect();
            let pad = 33usize.saturating_sub(truncated.chars().count());
            let _ = writeln!(buf, " {}┌───────────────────────────────────┬───┐\x1b[0m\x1b[K\r", color);
            let _ = writeln!(
                buf,
                " {}│ {}{} │ \x1b[1;31m×\x1b[0m{} │\x1b[0m\x1b[K\r",
                color,
                truncated,
                " ".repeat(pad),
                color
            );
            let _ = writeln!(buf, " {}└───────────────────────────────────┴───┘\x1b[0m\x1b[K\r", color);
        } else if slot == 0 {
            let _ = writeln!(buf, "\x1b[K\r");
            let msg = "На этот день задач и событий нет";
            let _ = writeln!(buf, "\x1b[2;37m{}\x1b[0m\x1b[K\r", center_text(msg, msg.chars().count(), cols));
            let _ = writeln!(buf, "\x1b[K\r");
        } else {
            let _ = writeln!(buf, "\x1b[K\r");
            let _ = writeln!(buf, "\x1b[K\r");
            let _ = writeln!(buf, "\x1b[K\r");
        }
    }

    // Row 27: Separator
    let _ = writeln!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_thin);

    // Rows 28..30: Bottom action buttons
    let _ = writeln!(buf, " \x1b[1;32m┌──────────────────┐\x1b[0m   \x1b[1;33m┌──────────────────┐\x1b[0m\x1b[K\r");
    let _ = writeln!(buf, " \x1b[1;32m│   + Добавить     │\x1b[0m   \x1b[1;33m│    ← В Меню      │\x1b[0m\x1b[K\r");
    let _ = writeln!(buf, " \x1b[1;32m└──────────────────┘\x1b[0m   \x1b[1;33m└──────────────────┘\x1b[0m\x1b[K\r");

    // Row 31: Hint
    let hint = "Тап по дню: выбор | По задаче: ✓ | ×: удал.";
    let _ = writeln!(buf, "\x1b[2;37m{}\x1b[0m\x1b[K\r", center_text(hint, hint.chars().count(), cols));

    // Row 32: Bottom border (NO NEWLINE)
    let _ = write!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_h);
    buf
}

fn render_add_event(
    cols: usize,
    bat: &BatteryInfo,
    smoothed_current: f32,
    cal: &CalendarState,
) -> String {
    let mut buf = String::with_capacity(4096);
    buf.push_str("\x1b[H");
    render_header(&mut buf, cols, bat, smoothed_current);

    let border_h = "═".repeat(cols);
    let border_thin = "─".repeat(cols);

    // Row 3: Title
    let _ = writeln!(
        buf,
        " \x1b[1;32m+ НОВОЕ СОБЫТИЕ: {}\x1b[0m\x1b[K\r",
        cal.selected_date.format("%d.%m.%Y")
    );
    // Row 4: Separator
    let _ = writeln!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_thin);

    // Rows 5..7: Time picker
    let _ = writeln!(buf, " \x1b[1;36m┌───┐    ┌───┐     ┌───┐    ┌───┐\x1b[0m\x1b[K\r");
    let _ = writeln!(
        buf,
        " \x1b[1;36m│ - │\x1b[0m \x1b[1;37m{:02}\x1b[0m \x1b[1;36m│ + │\x1b[0m  \x1b[1;37m:\x1b[0m  \x1b[1;36m│ - │\x1b[0m \x1b[1;37m{:02}\x1b[0m \x1b[1;36m│ + │\x1b[0m\x1b[K\r",
        cal.draft_hour, cal.draft_minute
    );
    let _ = writeln!(buf, " \x1b[1;36m└───┘    └───┘     └───┘    └───┘\x1b[0m\x1b[K\r");

    // Row 8: Recurrence label
    let _ = writeln!(buf, " \x1b[1;36m▶ ПОВТОР:\x1b[0m\x1b[K\r");

    // Rows 9..11: 4 recurrence boxes
    let make_rec_box = |active: bool, label: &str| -> (String, String, String) {
        let color = if active { "\x1b[1;32m" } else { "\x1b[2;37m" };
        let m = if active { "●" } else { " " };
        let txt = format!("{}{}", m, label);
        let pad = 8usize.saturating_sub(txt.chars().count());
        (
            format!("{}┌────────┐\x1b[0m", color),
            format!("{}│{}{}│\x1b[0m", color, txt, " ".repeat(pad)),
            format!("{}└────────┘\x1b[0m", color),
        )
    };
    let (r0_t, r0_m, r0_b) = make_rec_box(cal.draft_recur == Recurrence::None, "Разово");
    let (r1_t, r1_m, r1_b) = make_rec_box(cal.draft_recur == Recurrence::Daily, "День");
    let (r2_t, r2_m, r2_b) = make_rec_box(cal.draft_recur == Recurrence::Weekly, "Неделя");
    let (r3_t, r3_m, r3_b) = make_rec_box(cal.draft_recur == Recurrence::Yearly, "Год ★");
    let _ = writeln!(buf, " {} {} {} {}\x1b[K\r", r0_t, r1_t, r2_t, r3_t);
    let _ = writeln!(buf, " {} {} {} {}\x1b[K\r", r0_m, r1_m, r2_m, r3_m);
    let _ = writeln!(buf, " {} {} {} {}\x1b[K\r", r0_b, r1_b, r2_b, r3_b);

    // Row 12: Title input box
    let _ = writeln!(
        buf,
        " \x1b[1;36m▶ НАЗВАНИЕ:\x1b[0m \x1b[1;37m{}_\x1b[0m\x1b[K\r",
        cal.draft_title
    );

    // Rows 13..15: Quick presets
    let (p0_t, p0_m, p0_b) = make_rec_box(cal.draft_title == "Задача", "Задача");
    let (p1_t, p1_m, p1_b) = make_rec_box(cal.draft_title == "День рождения", "Д.рожд");
    let (p2_t, p2_m, p2_b) = make_rec_box(cal.draft_title == "Встреча", "Встреча");
    let (p3_t, p3_m, p3_b) = make_rec_box(cal.draft_title == "Звонок", "Звонок");
    let _ = writeln!(buf, " {} {} {} {}\x1b[K\r", p0_t, p1_t, p2_t, p3_t);
    let _ = writeln!(buf, " {} {} {} {}\x1b[K\r", p0_m, p1_m, p2_m, p3_m);
    let _ = writeln!(buf, " {} {} {} {}\x1b[K\r", p0_b, p1_b, p2_b, p3_b);

    // Rows 16..21: 3-row touch keyboard (2 lines per row = 64px height)
    for kb_row in KB_ROWS {
        let mut line = String::from(" ");
        for k in kb_row {
            let _ = write!(line, "[{}] ", k);
        }
        let _ = writeln!(buf, "\x1b[1;37m{}\x1b[0m\x1b[K\r", line);
        let _ = writeln!(buf, "\x1b[K\r");
    }

    // Rows 22..23: Space & Clear
    let _ = writeln!(buf, " \x1b[1;33m[     Пробел     ]   [   Очистить   ]\x1b[0m\x1b[K\r");
    let _ = writeln!(buf, "\x1b[K\r");

    // Rows 24..26: Save & Cancel
    let _ = writeln!(buf, " \x1b[1;32m┌──────────────────┐\x1b[0m   \x1b[1;31m┌──────────────────┐\x1b[0m\x1b[K\r");
    let _ = writeln!(buf, " \x1b[1;32m│   ✓ Сохранить    │\x1b[0m   \x1b[1;31m│    ✕ Отмена      │\x1b[0m\x1b[K\r");
    let _ = writeln!(buf, " \x1b[1;32m└──────────────────┘\x1b[0m   \x1b[1;31m└──────────────────┘\x1b[0m\x1b[K\r");

    // Row 27: Bottom border (NO NEWLINE)
    let _ = write!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_h);
    buf
}

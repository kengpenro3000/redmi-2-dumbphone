use crate::calendar::{format_duration, CalendarEvent, CalendarState};
use crate::{estimate_compact_time_string, strip_ansi_len, BatteryInfo};
use chrono::Local;
use std::fmt::Write as FmtWrite;
use std::time::Instant;

pub enum TimerTouchOutcome {
    Stay,
    Changed,
}

pub struct TimerState {
    pub active_event_id: Option<u64>,
    pub started_at: Option<Instant>,
    pub selected_event_id: Option<u64>,
}

impl TimerState {
    pub fn new() -> Self {
        Self {
            active_event_id: None,
            started_at: None,
            selected_event_id: None,
        }
    }

    pub fn is_running(&self) -> bool {
        self.active_event_id.is_some() && self.started_at.is_some()
    }

    pub fn current_run_secs(&self) -> u64 {
        self.started_at.map(|t| t.elapsed().as_secs()).unwrap_or(0)
    }

    pub fn stop_and_save(&mut self, cal: &mut CalendarState) -> bool {
        if let (Some(id), Some(started)) = (self.active_event_id.take(), self.started_at.take()) {
            let secs = started.elapsed().as_secs();
            cal.add_spent_secs(id, secs);
            true
        } else {
            false
        }
    }

    pub fn toggle_task(&mut self, event_id: u64, cal: &mut CalendarState) {
        if self.active_event_id == Some(event_id) {
            self.stop_and_save(cal);
        } else {
            self.stop_and_save(cal);
            self.active_event_id = Some(event_id);
            self.started_at = Some(Instant::now());
            self.selected_event_id = Some(event_id);
        }
    }

    pub fn displayed_secs(&self, ev: &CalendarEvent) -> u64 {
        let extra = if self.active_event_id == Some(ev.id) {
            self.current_run_secs()
        } else {
            0
        };
        ev.spent_secs.saturating_add(extra)
    }
}

pub fn handle_timer_touch(
    _cur_x: i32,
    cur_y: i32,
    timer: &mut TimerState,
    cal: &mut CalendarState,
) -> TimerTouchOutcome {
    let today_tasks: Vec<CalendarEvent> = cal
        .today_tasks_by_proximity(Local::now())
        .into_iter()
        .cloned()
        .collect();

    // Rows 5..9 (y: 180..360): Hero Start / Stop button for selected or active task
    if (180..360).contains(&cur_y) {
        let target_id = timer
            .selected_event_id
            .or(timer.active_event_id)
            .or_else(|| today_tasks.first().map(|e| e.id));
        if let Some(id) = target_id {
            timer.toggle_task(id, cal);
            return TimerTouchOutcome::Changed;
        }
        return TimerTouchOutcome::Stay;
    }

    // Rows 11..28 (y: 396..1044): 6 task slots (3 lines = 108px each) -> tap selects task
    if (396..1044).contains(&cur_y) {
        let slot = ((cur_y - 396) / 108) as usize;
        if let Some(ev) = today_tasks.get(slot) {
            timer.selected_event_id = Some(ev.id);
            return TimerTouchOutcome::Changed;
        }
        return TimerTouchOutcome::Stay;
    }

    // Rows 30..32 (y: 1080..1200): [ Стоп | ✓ Готово ]
    if (1065..=1205).contains(&cur_y) {
        if timer.is_running() {
            timer.stop_and_save(cal);
            return TimerTouchOutcome::Changed;
        } else if let Some(id) = timer
            .selected_event_id
            .or_else(|| today_tasks.first().map(|e| e.id))
        {
            cal.toggle_done(id);
            return TimerTouchOutcome::Changed;
        }
        return TimerTouchOutcome::Stay;
    }

    TimerTouchOutcome::Stay
}

fn render_header(buf: &mut String, cols: usize, bat: &BatteryInfo, smoothed_current: f32) {
    let now = Local::now();
    let time_short = now.format("%H:%M").to_string();
    let compact_time_left = estimate_compact_time_string(bat, smoothed_current);
    let (bat_color, icon) = if bat.is_charging {
        ("\x1b[1;32m", "⚡")
    } else if bat.capacity <= 15 {
        ("\x1b[1;31m", "")
    } else if bat.capacity <= 30 {
        ("\x1b[1;33m", "")
    } else {
        ("\x1b[1;32m", "")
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

pub fn render_timer(
    cols: usize,
    _rows: usize,
    bat: &BatteryInfo,
    smoothed_current: f32,
    timer: &TimerState,
    cal: &CalendarState,
) -> String {
    let mut buf = String::with_capacity(4096);
    buf.push_str("\x1b[H");
    render_header(&mut buf, cols, bat, smoothed_current);

    let border_h = "═".repeat(cols);
    let border_thin = "─".repeat(cols);

    let today_tasks = cal.today_tasks_by_proximity(Local::now());
    let active_ev = timer
        .selected_event_id
        .and_then(|id| today_tasks.iter().copied().find(|e| e.id == id))
        .or_else(|| {
            timer
                .active_event_id
                .and_then(|id| today_tasks.iter().copied().find(|e| e.id == id))
        })
        .or_else(|| today_tasks.first().copied());

    // Row 3: Title bar
    if timer.is_running() {
        let _ = writeln!(buf, " \x1b[1;32m⏱  ТАЙМЕР                  [▶]\x1b[0m\x1b[K\r");
    } else {
        let _ = writeln!(buf, " \x1b[1;36m⏱  ТАЙМЕР                  [⏸]\x1b[0m\x1b[K\r");
    }
    // Row 4: Separator
    let _ = writeln!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_thin);

    // Rows 5..9: Hero Box (38 chars wide + 1 leading space = 39 <= 40)
    if let Some(ev) = active_ev {
        let is_this_running = timer.active_event_id == Some(ev.id);
        let box_color = if is_this_running { "\x1b[1;32m" } else { "\x1b[1;36m" };
        let status_icon = if is_this_running { "▶" } else { "⏸" };
        let raw_title = format!("{} {:02}:{:02} {}", status_icon, ev.hour, ev.minute, ev.title);
        let title_fit: String = raw_title.chars().take(34).collect();
        let t_pad = 34usize.saturating_sub(title_fit.chars().count());

        let total_secs = timer.displayed_secs(ev);
        let dur_str = format_duration(total_secs);
        let dur_line = dur_str;
        let d_pad_l = 36usize.saturating_sub(dur_line.chars().count()) / 2;
        let d_pad_r = 36usize.saturating_sub(dur_line.chars().count() + d_pad_l);

        let action_txt = if is_this_running {
            "[ ⏸ Стоп ]"
        } else {
            "[ ▶ Старт ]"
        };
        let a_pad_l = 36usize.saturating_sub(action_txt.chars().count()) / 2;
        let a_pad_r = 36usize.saturating_sub(action_txt.chars().count() + a_pad_l);

        let _ = writeln!(buf, " {}┌────────────────────────────────────┐\x1b[0m\x1b[K\r", box_color);
        let _ = writeln!(buf, " {}│ \x1b[1;37m{}{}{} │\x1b[0m\x1b[K\r", box_color, title_fit, " ".repeat(t_pad), box_color);
        let _ = writeln!(buf, " {}│{}\x1b[1;33m{}{}{}{}│\x1b[0m\x1b[K\r", box_color, " ".repeat(d_pad_l), dur_line, " ".repeat(d_pad_r), box_color, "");
        let _ = writeln!(buf, " {}│{}{}{}{}│\x1b[0m\x1b[K\r", box_color, " ".repeat(a_pad_l), action_txt, " ".repeat(a_pad_r), box_color);
        let _ = writeln!(buf, " {}└────────────────────────────────────┘\x1b[0m\x1b[K\r", box_color);
    } else {
        let _ = writeln!(buf, " \x1b[37m┌────────────────────────────────────┐\x1b[0m\x1b[K\r");
        let _ = writeln!(buf, " \x1b[37m│                                    │\x1b[0m\x1b[K\r");
        let _ = writeln!(buf, " \x1b[37m│                —                 │\x1b[0m\x1b[K\r");
        let _ = writeln!(buf, " \x1b[37m│                                    │\x1b[0m\x1b[K\r");
        let _ = writeln!(buf, " \x1b[37m└────────────────────────────────────┘\x1b[0m\x1b[K\r");
    }

    // Row 10: Section Header
    let _ = writeln!(buf, "\x1b[1;33m─ Задачи ───────────────────────────────\x1b[0m\x1b[K\r");

    // Rows 11..28: 6 task slots (3 lines each)
    for slot in 0..6 {
        if let Some(ev) = today_tasks.get(slot) {
            let is_this_running = timer.active_event_id == Some(ev.id);
            let is_selected = timer.selected_event_id == Some(ev.id);
            let (color, icon) = if is_this_running {
                ("\x1b[1;32m", "▶")
            } else if ev.done {
                ("\x1b[37m", "✓")
            } else if is_selected {
                ("\x1b[1;36m", "•")
            } else {
                ("\x1b[1;37m", " ")
            };

            let left_raw = format!("{} {:02}:{:02} {}", icon, ev.hour, ev.minute, ev.title);
            let left_fit: String = left_raw.chars().take(24).collect();
            let l_pad = 24usize.saturating_sub(left_fit.chars().count());

            let dur_str = format_duration(timer.displayed_secs(ev));
            let r_pad_l = 8usize.saturating_sub(dur_str.chars().count()) / 2;
            let r_pad_r = 8usize.saturating_sub(dur_str.chars().count() + r_pad_l);

            let _ = writeln!(buf, " {}┌──────────────────────────┬────────┐\x1b[0m\x1b[K\r", color);
            let _ = writeln!(
                buf,
                " {}│ {}{} │{}{}{}{}│\x1b[0m\x1b[K\r",
                color,
                left_fit,
                " ".repeat(l_pad),
                " ".repeat(r_pad_l),
                dur_str,
                " ".repeat(r_pad_r),
                color
            );
            let _ = writeln!(buf, " {}└──────────────────────────┴────────┘\x1b[0m\x1b[K\r", color);
        } else {
            let _ = writeln!(buf, "\x1b[K\r");
            let _ = writeln!(buf, "\x1b[K\r");
            let _ = writeln!(buf, "\x1b[K\r");
        }
    }

    // Row 29: Separator
    let _ = writeln!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_thin);

    // Rows 30..32: Bottom action button
    let left_btn = if timer.is_running() {
        " │              ⏸ Стоп                │"
    } else {
        " │             ✓ Готово               │"
    };
    let left_col = if timer.is_running() { "\x1b[1;31m" } else { "\x1b[1;32m" };
    let _ = writeln!(buf, " {}┌────────────────────────────────────┐\x1b[0m\x1b[K\r", left_col);
    let _ = writeln!(buf, "{}{}\x1b[0m\x1b[K\r", left_col, left_btn);
    let _ = writeln!(buf, " {}└────────────────────────────────────┘\x1b[0m\x1b[K\r", left_col);

    // Row 33: Bottom border (NO NEWLINE)
    let _ = write!(buf, "\x1b[1;33m{}\x1b[0m\x1b[K\r", border_h);
    buf
}

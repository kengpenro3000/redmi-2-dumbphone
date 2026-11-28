use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::io::AsRawFd;

fn main() {
    println!("=== INPUT EVENT MONITOR ===");
    println!("Listening on all /dev/input/event* devices for 15 seconds...");
    println!("👉 TAP THE SCREEN AND TAP THE RED BUTTONS (Menu, Home, Back) NOW!");

    let mut fds = Vec::new();
    let mut names = Vec::new();

    if let Ok(entries) = fs::read_dir("/dev/input") {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().unwrap_or_default().to_string_lossy().to_string();
            if name.starts_with("event") {
                if let Ok(file) = OpenOptions::new().read(true).open(&path) {
                    fds.push(file);
                    names.push(name);
                }
            }
        }
    }

    let poll_fds: Vec<libc::pollfd> = fds
        .iter()
        .map(|f| libc::pollfd {
            fd: f.as_raw_fd(),
            events: libc::POLLIN,
            revents: 0,
        })
        .collect();

    let start = std::time::Instant::now();
    let mut log_file = OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(true)
        .open("/tmp/input_debug.log")
        .ok();

    while start.elapsed().as_secs() < 15 {
        let mut poll_fds_copy = poll_fds.clone();
        let ret = unsafe {
            libc::poll(
                poll_fds_copy.as_mut_ptr(),
                poll_fds_copy.len() as libc::nfds_t,
                100,
            )
        };

        if ret > 0 {
            for (idx, pfd) in poll_fds_copy.iter().enumerate() {
                if (pfd.revents & libc::POLLIN) != 0 {
                    let mut ev: libc::input_event = unsafe { std::mem::zeroed() };
                    let size = std::mem::size_of::<libc::input_event>();
                    let bytes = unsafe { libc::read(pfd.fd, &mut ev as *mut _ as *mut libc::c_void, size) };
                    if bytes == size as isize {
                        let type_name = match ev.type_ {
                            0 => "EV_SYN",
                            1 => "EV_KEY",
                            2 => "EV_REL",
                            3 => "EV_ABS",
                            4 => "EV_MSC",
                            _ => "OTHER",
                        };

                        let code_desc = match (ev.type_, ev.code) {
                            (1, 114) => "KEY_VOLUMEDOWN",
                            (1, 115) => "KEY_VOLUMEUP",
                            (1, 116) => "KEY_POWER",
                            (1, 139) => "KEY_MENU",
                            (1, 158) => "KEY_BACK",
                            (1, 172) => "KEY_HOMEPAGE",
                            (1, 217) => "KEY_SEARCH",
                            (1, 240) => "KEY_UNKNOWN_TOUCH",
                            (1, 330) => "BTN_TOUCH",
                            (1, 580) => "KEY_APPSELECT",
                            (3, 0) => "ABS_X",
                            (3, 1) => "ABS_Y",
                            (3, 0x35) => "ABS_MT_POSITION_X",
                            (3, 0x36) => "ABS_MT_POSITION_Y",
                            (3, 0x39) => "ABS_MT_TRACKING_ID",
                            _ => "",
                        };

                        let msg = format!(
                            "[{}] type={:<6} (0x{:02x}) code={:<4} (0x{:04x}) value={:<6} {}\n",
                            names[idx], type_name, ev.type_, ev.code, ev.code, ev.value, code_desc
                        );
                        print!("{}", msg);
                        let _ = io::stdout().flush();
                        if let Some(ref mut f) = log_file {
                            let _ = f.write_all(msg.as_bytes());
                            let _ = f.flush();
                        }
                    }
                }
            }
        }
    }

    println!("Finished listening.");
}

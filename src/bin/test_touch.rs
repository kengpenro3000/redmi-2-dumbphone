use std::fs::OpenOptions;
use std::os::unix::io::AsRawFd;

fn main() {
    println!("========================================================");
    println!("     REDMI 2 (wt88047) TOUCH & CAPACITIVE BUTTON TEST   ");
    println!("========================================================");
    println!("Listening on /dev/input/event3 for 20 seconds...");
    println!("👉 TAP THE SCREEN and TAP THE RED CAPACITIVE BUTTONS:");
    println!("   [Menu]  [Home]  [Back]");
    println!("--------------------------------------------------------\n");

    let file = match OpenOptions::new().read(true).open("/dev/input/event3") {
        Ok(f) => f,
        Err(e) => {
            println!("Error opening /dev/input/event3: {}", e);
            println!("Run with: sudo ~/bin/test_touch");
            return;
        }
    };

    let fd = file.as_raw_fd();
    let mut poll_fd = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };

    let start = std::time::Instant::now();
    let mut cur_x = -1;
    let mut cur_y = -1;

    while start.elapsed().as_secs() < 20 {
        let ret = unsafe { libc::poll(&mut poll_fd, 1, 100) };
        if ret > 0 && (poll_fd.revents & libc::POLLIN) != 0 {
            let mut ev: libc::input_event = unsafe { std::mem::zeroed() };
            let size = std::mem::size_of::<libc::input_event>();
            let bytes = unsafe { libc::read(fd, &mut ev as *mut _ as *mut libc::c_void, size) };
            if bytes == size as isize {
                if ev.type_ == 3 {
                    // EV_ABS
                    if ev.code == 0x35 {
                        cur_x = ev.value;
                    } else if ev.code == 0x36 {
                        cur_y = ev.value;
                    }
                } else if ev.type_ == 1 && ev.code == 330 && ev.value == 1 {
                    // BTN_TOUCH DOWN
                    println!("👉 TOUCH DOWN at: X = {:4}, Y = {:4}", cur_x, cur_y);
                    if cur_y >= 1200 {
                        if cur_x < 240 {
                            println!("   >>> [MENU BUTTON AREA] Detected! <<<");
                        } else if cur_x < 480 {
                            println!("   >>> [HOME BUTTON AREA] Detected! <<<");
                        } else {
                            println!("   >>> [BACK BUTTON AREA] Detected! <<<");
                        }
                    }
                } else if ev.type_ == 1 && ev.code == 330 && ev.value == 0 {
                    // BTN_TOUCH UP
                    println!("👆 TOUCH UP   at: X = {:4}, Y = {:4}", cur_x, cur_y);
                } else if ev.type_ == 1 && ev.value == 1 {
                    // Discrete Key Event
                    println!("🔑 KEY EVENT: code = {}", ev.code);
                }
            }
        }
    }

    println!("\nTest finished.");
}

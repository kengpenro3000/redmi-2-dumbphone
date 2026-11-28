use std::fs::OpenOptions;
use std::os::unix::io::AsRawFd;
use std::thread;
use std::time::Duration;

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

fn main() {
    println!("Testing vibrator on /dev/input/event4...");
    let file = match OpenOptions::new().read(true).write(true).open("/dev/input/event4") {
        Ok(f) => f,
        Err(e) => {
            println!("Failed to open /dev/input/event4: {}", e);
            println!("(Hint: try running with sudo or check permissions)");
            return;
        }
    };

    let fd = file.as_raw_fd();
    let mut effect = ff_effect {
        type_: 0x50, // FF_RUMBLE
        id: -1,
        direction: 0,
        trigger: ff_trigger::default(),
        replay: ff_replay {
            length: 1000, // 1 sec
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
    }

    let ret = unsafe { libc::ioctl(fd, EVIOCSFF, &mut effect) };
    if ret < 0 {
        let err = std::io::Error::last_os_error();
        println!("ioctl(EVIOCSFF) failed: {}", err);
        return;
    }

    println!("Force feedback effect created successfully (ID: {})", effect.id);

    let play = libc::input_event {
        time: libc::timeval { tv_sec: 0, tv_usec: 0 },
        type_: 0x15, // EV_FF
        code: effect.id as u16,
        value: 1, // 1 = play
    };

    let bytes = unsafe {
        libc::write(
            fd,
            &play as *const _ as *const libc::c_void,
            std::mem::size_of::<libc::input_event>(),
        )
    };

    if bytes < 0 {
        let err = std::io::Error::last_os_error();
        println!("write(EV_FF) failed: {}", err);
    } else {
        println!(">>> VIBRATION STARTED (1000ms)! Check the phone! <<<");
        thread::sleep(Duration::from_millis(1200));
        println!("Done.");
    }
}

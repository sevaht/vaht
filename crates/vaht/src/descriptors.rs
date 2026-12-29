//! Room for the file descriptors vaht will have open.

use std::fs::File;

/// How many descriptors there is room for from the start: as many as Linux
/// lets a program have, unless told otherwise.
const ROOM: u32 = 1024;

/// Has the kernel make room for vaht's descriptors now.
///
/// It makes room for 64 at first, and for twice as many whenever they run
/// out. Once a program has threads, that keeps whatever asked for a
/// descriptor waiting 10 to 40 milliseconds (an RCU grace period): as vaht
/// started, and in the middle of a session as windows opened. Before a thread
/// starts it takes a few microseconds, and the kernel never takes the room
/// back.
///
/// Call it before threads start. Failing costs only those waits, so it is
/// not told of.
pub fn make_room() {
    // A copy with the highest number needs all the room below it, and is
    // closed at once.
    if let Ok(file) = File::open("/dev/null") {
        let most = rustix::process::getrlimit(rustix::process::Resource::Nofile)
            .current
            .and_then(|limit| u32::try_from(limit).ok())
            .map_or(ROOM, |limit| limit.min(ROOM));
        let highest = i32::try_from(most.saturating_sub(1)).unwrap_or(0);
        drop(rustix::io::fcntl_dupfd_cloexec(&file, highest));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn there_is_room_for_as_many_as_a_program_may_have() {
        make_room();
        let status = std::fs::read_to_string("/proc/self/status").expect("Linux has it");
        let room: u32 = status
            .lines()
            .find_map(|line| line.strip_prefix("FDSize:"))
            .and_then(|number| number.trim().parse().ok())
            .expect("the kernel says how much room there is");
        assert!(room >= ROOM, "room for {room}");
    }
}

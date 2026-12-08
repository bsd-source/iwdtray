//! Data actually moving over an interface, from the kernel's byte counters
//! in `/sys/class/net/<name>/statistics`, readable without root. iwd only
//! reports the link rate, the most the radio could carry, which hardly
//! moves with use.

use std::path::Path;
use std::time::{Duration, Instant};

/// Download and upload speeds in bits per second.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rates {
    pub down: f64,
    pub up: f64,
}

/// Samples further apart than this are not compared: an average over a
/// long gap (the Nearby tab hidden a while) would be stale as "now".
const MAX_GAP: Duration = Duration::from_secs(3);

/// The last sample of one interface's counters.
struct Sample {
    iface: String,
    at: Instant,
    rx: u64,
    tx: u64,
}

/// Turns successive counter readings into speeds.
#[derive(Default)]
pub struct Meter {
    last: Option<Sample>,
}

impl Meter {
    /// Reads `iface`'s counters and returns the speeds since the last read
    /// of the same interface, or `None` on the first read (or if they can't
    /// be read).
    pub fn sample(&mut self, iface: &str) -> Option<Rates> {
        let Some((rx, tx)) = read_counters(iface) else {
            self.reset();
            return None;
        };
        self.update(iface, rx, tx, Instant::now())
    }

    /// Forgets the last reading, as when the link goes down.
    pub fn reset(&mut self) {
        self.last = None;
    }

    fn update(&mut self, iface: &str, rx: u64, tx: u64, at: Instant) -> Option<Rates> {
        let previous = self.last.replace(Sample {
            iface: iface.to_owned(),
            at,
            rx,
            tx,
        })?;
        let elapsed = at.checked_duration_since(previous.at)?;
        // Another interface, a stale reading, or counters that went back
        // (the interface was reset): start again from this reading.
        if previous.iface != iface
            || elapsed.is_zero()
            || elapsed > MAX_GAP
            || rx < previous.rx
            || tx < previous.tx
        {
            return None;
        }
        let per_second = |bytes: u64| {
            // Counts in a second fit in an f64 exactly enough for display.
            #[allow(clippy::cast_precision_loss)]
            let bits = (bytes * 8) as f64;
            bits / elapsed.as_secs_f64()
        };
        Some(Rates {
            down: per_second(rx - previous.rx),
            up: per_second(tx - previous.tx),
        })
    }
}

/// `iface`'s received and transmitted byte counts.
fn read_counters(iface: &str) -> Option<(u64, u64)> {
    // The name comes from iwd; keep it to one path component regardless.
    if iface.is_empty() || iface.contains('/') || iface == "." || iface == ".." {
        return None;
    }
    let dir = Path::new("/sys/class/net").join(iface).join("statistics");
    let read = |name: &str| {
        std::fs::read_to_string(dir.join(name))
            .ok()?
            .trim()
            .parse()
            .ok()
    };
    Some((read("rx_bytes")?, read("tx_bytes")?))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::{Meter, Rates};

    #[test]
    fn speeds_come_from_the_change_per_second() {
        let mut meter = Meter::default();
        let t = Instant::now();
        assert_eq!(meter.update("wlan0", 1_000, 500, t), None);
        // 250 000 bytes down and 1 250 up in one second.
        let rates = meter.update("wlan0", 251_000, 1_750, t + Duration::from_secs(1));
        assert_eq!(
            rates,
            Some(Rates {
                down: 2_000_000.0,
                up: 10_000.0
            })
        );
        // Half a second later, half as many bytes is the same speed.
        let rates = meter.update("wlan0", 376_000, 2_375, t + Duration::from_millis(1500));
        assert_eq!(
            rates,
            Some(Rates {
                down: 2_000_000.0,
                up: 10_000.0
            })
        );
    }

    #[test]
    fn starts_again_rather_than_report_nonsense() {
        let mut meter = Meter::default();
        let t = Instant::now();
        meter.update("wlan0", 5_000, 5_000, t);
        // Another device: its counters aren't comparable.
        assert_eq!(
            meter.update("wlan3", 9_000, 9_000, t + Duration::from_secs(1)),
            None
        );
        // Counters reset to zero when the interface was brought down.
        assert_eq!(
            meter.update("wlan3", 10, 10, t + Duration::from_secs(2)),
            None
        );
        // A long gap since the last reading.
        assert_eq!(
            meter.update("wlan3", 20, 20, t + Duration::from_secs(10)),
            None
        );
        assert!(
            meter
                .update("wlan3", 20, 20, t + Duration::from_secs(11))
                .is_some()
        );
        meter.reset();
        assert_eq!(
            meter.update("wlan3", 30, 30, t + Duration::from_secs(12)),
            None
        );
    }

    #[test]
    fn odd_interface_names_are_not_read() {
        let mut meter = Meter::default();
        assert_eq!(meter.sample("../../etc"), None);
        assert_eq!(meter.sample(""), None);
    }

    #[test]
    fn reads_the_loopback_counters() {
        // `lo` exists on every Linux machine with /sys mounted.
        let mut meter = Meter::default();
        assert_eq!(meter.sample("lo"), None);
        std::thread::sleep(Duration::from_millis(20));
        assert!(meter.sample("lo").is_some());
    }
}

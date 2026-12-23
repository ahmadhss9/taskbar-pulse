use crate::net::{
    network::{Bytes, Rates},
    storage,
};
use chrono::{Local, TimeZone};
use serde::{Deserialize, Serialize};
use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Peak {
    pub speed: f64,
    pub at: Option<i64>,
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Latency {
    pub min: u32,
    pub max: u32,
    pub sum: u64,
    pub count: u64,
}

impl Latency {
    fn add(&mut self, ms: u32) {
        self.min = if self.count == 0 {
            ms
        } else {
            self.min.min(ms)
        };
        self.max = self.max.max(ms);
        self.sum = self.sum.saturating_add(u64::from(ms));
        self.count = self.count.saturating_add(1);
    }

    pub fn average(&self) -> Option<f64> {
        (self.count > 0).then(|| self.sum as f64 / self.count as f64)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Record {
    pub started: i64,
    pub duration: u64,
    pub down: u64,
    pub up: u64,
    pub peak_down: Peak,
    pub peak_up: Peak,
    pub ping: Latency,
    pub adapter: Option<String>,
}

impl Record {
    fn new() -> Self {
        Self {
            started: Local::now().timestamp(),
            duration: 0,
            down: 0,
            up: 0,
            peak_down: Peak::default(),
            peak_up: Peak::default(),
            ping: Latency::default(),
            adapter: None,
        }
    }

    fn traffic(&mut self, bytes: Bytes, rates: Rates) {
        self.down = self.down.saturating_add(bytes.down);
        self.up = self.up.saturating_add(bytes.up);
        if rates.down > self.peak_down.speed {
            self.peak_down = Peak {
                speed: rates.down,
                at: Some(Local::now().timestamp()),
            };
        }
        if rates.up > self.peak_up.speed {
            self.peak_up = Peak {
                speed: rates.up,
                at: Some(Local::now().timestamp()),
            };
        }
    }
}

pub struct Session {
    pub record: Record,
    pub previous: Option<Record>,
    pub storage_error: bool,
    began: Instant,
    last_write: Instant,
}

thread_local! {
    pub static SESSION: RefCell<Session> = RefCell::new(Session::open());
}

impl Session {
    fn open() -> Self {
        let current: Option<Record> = storage::read("session.json");
        let mut previous = storage::read("previous-session.json");
        let mut storage_error = false;
        if let Some(record) = current {
            storage_error = storage::write("previous-session.json", &record).is_err();
            previous = Some(record);
        }
        Self {
            record: Record::new(),
            previous,
            storage_error,
            began: Instant::now(),
            last_write: Instant::now(),
        }
    }

    pub fn traffic(&mut self, bytes: Bytes, rates: Rates, adapter: Option<&str>) {
        self.record.traffic(bytes, rates);
        if let Some(name) = adapter
            && self.record.adapter.as_deref() != Some(name)
        {
            self.record.adapter = Some(name.into());
        }
        self.record.duration = self.began.elapsed().as_secs();
        if self.last_write.elapsed() >= Duration::from_secs(30) {
            self.save();
        }
    }

    pub fn ping(&mut self, ping: u32) {
        self.record.ping.add(ping);
    }

    pub fn save(&mut self) {
        self.record.duration = self.began.elapsed().as_secs();
        let result = storage::write("session.json", &self.record);
        if let Err(error) = &result {
            eprintln!("Could not save NetSpeed session: {error}");
        }
        self.storage_error = result.is_err();
        self.last_write = Instant::now();
    }

    pub fn reset(&mut self) -> bool {
        self.record.duration = self.began.elapsed().as_secs();
        let new_record = Record::new();
        if storage::write("previous-session.json", &self.record)
            .and_then(|()| storage::write("session.json", &new_record))
            .is_err()
        {
            self.storage_error = true;
            return false;
        }
        self.previous = Some(std::mem::replace(&mut self.record, new_record));
        self.began = Instant::now();
        self.last_write = self.began;
        self.storage_error = false;
        true
    }
}

pub fn time(at: i64, format: &str) -> String {
    Local
        .timestamp_opt(at, 0)
        .single()
        .map_or("—".into(), |value| value.format(format).to_string())
}

pub fn bytes(value: u64) -> String {
    for (unit, threshold) in [
        ("TB", 1_000_000_000_000u64),
        ("GB", 1_000_000_000),
        ("MB", 1_000_000),
        ("KB", 1_000),
    ] {
        if value >= threshold {
            return format!("{:.2} {unit}", value as f64 / threshold as f64);
        }
    }
    format!("{value} B")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn session_accumulates_bytes_peaks_and_ping() {
        let mut data = Record::new();
        data.traffic(
            Bytes { down: 1500, up: 10 },
            Rates {
                down: 1500.0,
                up: 10.0,
            },
        );
        data.traffic(
            Bytes { down: 100, up: 300 },
            Rates {
                down: 100.0,
                up: 300.0,
            },
        );
        data.traffic(Bytes::default(), Rates::default());
        for reading in [10, 30, 20] {
            data.ping.add(reading);
        }
        assert_eq!((data.down, data.up), (1600, 310));
        assert_eq!((data.peak_down.speed, data.peak_up.speed), (1500.0, 300.0));
        assert!(data.peak_down.at.is_some() && data.peak_up.at.is_some());
        let data: Record = serde_json::from_slice(&serde_json::to_vec(&data).unwrap()).unwrap();
        assert_eq!(
            (data.ping.min, data.ping.max, data.ping.average()),
            (10, 30, Some(20.0))
        );
    }
}

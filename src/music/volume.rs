use std::{
    cell::RefCell,
    ptr::null,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Media::Audio::{
            Endpoints::IAudioEndpointVolume, IMMDeviceEnumerator, MMDeviceEnumerator, eMultimedia,
            eRender,
        },
        System::Com::{CLSCTX_ALL, CoCreateInstance},
    },
    core::Result,
};
use windows_sys::Win32::System::Com::CoTaskMemFree;

pub const FEEDBACK_MS: u32 = 1_200;
const FEEDBACK_TIME: Duration = Duration::from_millis(FEEDBACK_MS as u64);

struct Endpoint {
    id: String,
    volume: IAudioEndpointVolume,
}

#[derive(Default)]
struct Adjustment {
    enumerator: Option<IMMDeviceEnumerator>,
    endpoint: Option<Endpoint>,
    percent: u8,
    last_input: Option<Instant>,
    changed: Option<Instant>,
    remainder: f32,
}

thread_local! {
    static ADJUSTMENT: RefCell<Adjustment> = RefCell::new(Adjustment::default());
}

impl Adjustment {
    fn bind_default_output(&mut self) -> Result<()> {
        unsafe {
            if self.enumerator.is_none() {
                self.enumerator = Some(CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?);
            }
            let device = self
                .enumerator
                .as_ref()
                .unwrap()
                .GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let raw_id = device.GetId()?;
            let id = raw_id.to_string();
            CoTaskMemFree(raw_id.0.cast());
            let id = id?;
            if self
                .endpoint
                .as_ref()
                .is_none_or(|current| current.id != id)
            {
                self.endpoint = Some(Endpoint {
                    id,
                    volume: device.Activate(CLSCTX_ALL, None)?,
                });
            }
            Ok(())
        }
    }
}

pub fn adjust(delta: f32) -> bool {
    ADJUSTMENT.with_borrow_mut(|state| {
        let now = Instant::now();
        let new_input = state
            .last_input
            .is_none_or(|last| now.duration_since(last) >= FEEDBACK_TIME);
        if new_input {
            state.remainder = 0.0;
            state.changed = None;
        }
        if new_input || state.endpoint.is_none() {
            // Resolve the output again at the beginning of each adjustment.
            if state.bind_default_output().is_err() {
                state.endpoint = None;
            }
        }
        state.last_input = Some(now);
        state.remainder += delta;
        let step = state.remainder.trunc();
        if step == 0.0 {
            return false;
        }
        state.remainder -= step;
        let result = state
            .endpoint
            .as_ref()
            .and_then(|endpoint| change(&endpoint.volume, step).ok());
        if let Some(percent) = result {
            state.percent = percent;
            state.changed = Some(now);
            true
        } else {
            state.endpoint = None;
            false
        }
    })
}

pub fn refresh() -> bool {
    ADJUSTMENT.with_borrow_mut(|state| {
        let previous = wave_count(true, state.percent);
        let level = state.bind_default_output().ok().and_then(|()| {
            state
                .endpoint
                .as_ref()
                .and_then(|endpoint| audible_level(&endpoint.volume).ok())
        });
        if level.is_none() {
            state.endpoint = None;
        }
        state.percent = level.unwrap_or_default();
        previous != wave_count(true, state.percent)
    })
}

pub fn waves(playing: bool) -> usize {
    ADJUSTMENT.with_borrow(|state| wave_count(playing, state.percent))
}

fn wave_count(playing: bool, percent: u8) -> usize {
    if !playing || percent == 0 {
        0
    } else {
        usize::from(percent).div_ceil(33).min(3)
    }
}

pub fn feedback() -> Option<u8> {
    ADJUSTMENT.with_borrow(|state| {
        state
            .changed
            .filter(|last| last.elapsed() < FEEDBACK_TIME)
            .map(|_| state.percent)
    })
}

pub fn clear_feedback() {
    ADJUSTMENT.with_borrow_mut(|state| state.changed = None);
}

pub fn clear() {
    ADJUSTMENT.replace(Adjustment::default());
}

fn audible_level(endpoint: &IAudioEndpointVolume) -> Result<u8> {
    unsafe {
        if endpoint.GetMute()?.as_bool() {
            return Ok(0);
        }
        Ok((endpoint.GetMasterVolumeLevelScalar()? * 100.0).round() as u8)
    }
}

fn change(endpoint: &IAudioEndpointVolume, step: f32) -> Result<u8> {
    unsafe {
        let muted = endpoint.GetMute()?.as_bool();
        if muted && step < 0.0 {
            return Ok(0);
        }
        let current = if muted {
            0.0
        } else {
            endpoint.GetMasterVolumeLevelScalar()?
        };
        let level = (current + step / 100.0).clamp(0.0, 1.0);
        endpoint.SetMasterVolumeLevelScalar(level, null())?;
        if muted {
            endpoint.SetMute(false, null())?;
        }
        audible_level(endpoint)
    }
}

#[cfg(test)]
mod tests {
    use super::wave_count;

    #[test]
    fn speaker_respects_pause_and_volume_bands() {
        for (level, waves) in [(0, 0), (1, 1), (33, 1), (34, 2), (66, 2), (67, 3), (100, 3)] {
            assert_eq!(wave_count(true, level), waves);
            assert_eq!(wave_count(false, level), 0);
        }
    }
}

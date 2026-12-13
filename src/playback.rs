//! Cooperatively scheduled playback. One display owner serializes every frame.
use crate::{Keypad, Region, animation};
use std::{
    io,
    time::{Duration, Instant},
};

struct Track {
    region: Region,
    frames: Vec<(Vec<u8>, Duration)>,
    index: usize,
    repeat: bool,
    due: Instant,
}
/// Nine independently animated keys or one whole-screen animation.
#[derive(Default)]
pub struct Playback {
    tracks: [Option<Track>; 10],
}
impl Playback {
    pub fn start(&mut self, key: Option<u8>, gif: &[u8], repeat: bool) -> io::Result<()> {
        let region = key.map(Region::key).transpose()?.unwrap_or(Region::SCREEN);
        let frames = animation(gif, region)?;
        if frames.is_empty() {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if key.is_none() {
            self.stop_all();
        } else {
            self.stop(None);
        }
        self.tracks[usize::from(key.unwrap_or(9))] = Some(Track {
            region,
            frames,
            index: 0,
            repeat,
            due: Instant::now(),
        });
        Ok(())
    }
    pub fn stop(&mut self, key: Option<u8>) {
        if let Some(i) = key {
            if i < 9 {
                self.tracks[i as usize] = None;
            }
        } else {
            self.tracks[9] = None;
        }
    }
    pub fn stop_all(&mut self) {
        self.tracks.fill_with(|| None);
    }
    /// Submit due frames and return the next deadline. None means idle.
    pub fn advance(&mut self, device: &mut Keypad) -> io::Result<Option<Instant>> {
        self.tick(Instant::now(), |region, bytes| {
            device.display(region, bytes)
        })
    }
    fn tick(
        &mut self,
        now: Instant,
        mut display: impl FnMut(Region, &[u8]) -> io::Result<()>,
    ) -> io::Result<Option<Instant>> {
        let mut next = None;
        for slot in &mut self.tracks {
            let Some(track) = slot else {
                continue;
            };
            if track.due <= now {
                let (frame, delay) = &track.frames[track.index];
                display(track.region, frame)?;
                track.due = now + *delay;
                track.index += 1;
                if track.index == track.frames.len() {
                    if !track.repeat {
                        *slot = None;
                        continue;
                    }
                    track.index = 0;
                }
            }
            next = Some(next.map_or(track.due, |t: Instant| t.min(track.due)));
        }
        Ok(next)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn play_stop_and_replace() -> io::Result<()> {
        let mut gif = vec![];
        image::codecs::gif::GifEncoder::new(&mut gif)
            .encode(&[1, 2, 3], 1, 1, image::ExtendedColorType::Rgb8)
            .map_err(io::Error::other)?;
        let mut player = Playback::default();
        player.start(Some(0), &gif, true)?;
        player.start(Some(1), &gif, false)?;
        let mut count = 0;
        let next = player.tick(Instant::now(), |region, bytes| {
            assert_eq!(region.2, 118);
            assert!(bytes.starts_with(&[255, 216]));
            count += 1;
            Ok(())
        })?;
        assert_eq!(count, 2);
        assert!(next.is_some());
        player.start(None, &gif, true)?;
        player.tick(Instant::now(), |region, _| {
            assert_eq!(region.2, 434);
            Ok(())
        })?;
        player.stop(None);
        assert_eq!(player.tick(Instant::now(), |_, _| Ok(()))?, None);
        Ok(())
    }
}

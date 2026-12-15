#![forbid(unsafe_code)]
#![deny(clippy::unwrap_used, clippy::expect_used)]
//! Linux transport and report codecs for the MX Creative Console.
mod playback;
use image::{AnimationDecoder, ImageDecoder, codecs::gif::GifDecoder};
pub use playback::Playback;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::PathBuf,
    time::Duration,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Grid(u8),
    Previous,
    Next,
    Dial(u16),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    Button(Button, bool),
    Rotation {
        wheel: bool,
        delta: i32,
        high_res: i32,
    },
}
#[derive(Default)]
pub struct Decoder {
    grid: u16,
    navigation: Option<Button>,
}
impl Decoder {
    pub fn decode(&mut self, data: &[u8]) -> Vec<Event> {
        let mut events = Vec::new();
        match data {
            [0x11, 255, 11, 0, state, id, ..] => {
                let new = match (state, id) {
                    (1, 161) => Some(Button::Previous),
                    (1, 162) => Some(Button::Next),
                    (0, _) => None,
                    _ => return events,
                };
                if new != self.navigation {
                    if let Some(old) = self.navigation {
                        events.push(Event::Button(old, false));
                    }
                    if let Some(key) = new {
                        events.push(Event::Button(key, true));
                    }
                    self.navigation = new;
                }
            }
            [0x13, 255, 2, 0, _, 1, keys @ ..] if !keys.is_empty() => {
                let mut new = 0;
                for &key in keys.iter().take_while(|&&k| k != 0) {
                    if !(1..=9).contains(&key) {
                        return events;
                    }
                    new |= 1 << (key - 1);
                }
                for i in 0..9 {
                    let bit = 1 << i;
                    if (self.grid ^ new) & bit != 0 {
                        events.push(Event::Button(Button::Grid(i), new & bit != 0));
                    }
                }
                self.grid = new;
            }
            _ => {}
        }
        events
    }
}

pub fn keypads() -> io::Result<Vec<PathBuf>> {
    let mut paths = Vec::new();
    for entry in fs::read_dir("/sys/class/hidraw")?.flatten() {
        if fs::read_to_string(entry.path().join("device/uevent"))
            .is_ok_and(|s| s.lines().any(|l| l == "HID_ID=0003:0000046D:0000C354"))
        {
            paths.push(PathBuf::from("/dev").join(entry.file_name()));
        }
    }
    paths.sort();
    Ok(paths)
}
pub fn dialpads() -> impl Iterator<Item = (PathBuf, evdev::Device)> {
    fs::read_dir("/sys/class/input")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name();
            if !name.to_str()?.starts_with("event") {
                return None;
            }
            let id = entry.path().join("device/id");
            if fs::read_to_string(id.join("vendor")).ok()?.trim() != "046d"
                || fs::read_to_string(id.join("product")).ok()?.trim() != "bc00"
            {
                return None;
            }
            let path = PathBuf::from("/dev/input").join(name);
            let device = evdev::Device::open(&path).ok()?;
            Some((path, device))
        })
        .filter(|(_, d)| d.input_id().vendor() == 0x046d && d.input_id().product() == 0xbc00)
}
pub fn dial_event(e: evdev::InputEvent) -> Option<Event> {
    let code = e.code();
    let v = e.value();
    match e.event_type() {
        evdev::EventType::KEY if matches!(v, 0 | 1) => {
            Some(Event::Button(Button::Dial(code), v == 1))
        }
        evdev::EventType::RELATIVE if matches!(code, 6..=9 | 11 | 12) => {
            let (delta, high_res) = match code {
                9 => (v.signum(), v),
                11 | 12 => (
                    if v.abs_diff(0) < 120 {
                        v.signum()
                    } else {
                        v / 120
                    },
                    v,
                ),
                _ => (v, v.saturating_mul(120)),
            };
            Some(Event::Rotation {
                wheel: matches!(code, 8 | 11),
                delta,
                high_res,
            })
        }
        _ => None,
    }
}

#[derive(Debug, Copy, Clone)]
pub struct Region(pub u16, pub u16, pub u16, pub u16);
impl Region {
    pub const SCREEN: Self = Self(23, 6, 434, 434);
    pub fn key(index: u8) -> io::Result<Self> {
        if index >= 9 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let i = u16::from(index);
        Ok(Self(23 + 158 * (i % 3), 6 + 158 * (i / 3), 118, 118))
    }
    fn validate(self) -> io::Result<()> {
        let Self(x, y, w, h) = self;
        if w == 0 || h == 0 || x.saturating_add(w) > 480 || y.saturating_add(h) > 480 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        Ok(())
    }
}
fn report(out: &mut impl Write, bytes: &[u8]) -> io::Result<()> {
    if out.write(bytes)? != bytes.len() {
        return Err(io::ErrorKind::WriteZero.into());
    }
    Ok(())
}
pub fn write_image(out: &mut impl Write, region: Region, mut jpeg: &[u8]) -> io::Result<()> {
    region.validate()?;
    if jpeg.is_empty() || jpeg.len() > 65535 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let Region(x, y, w, h) = region;
    let mut packet = [0u8; 4095];
    packet[..9].copy_from_slice(&[20, 255, 2, 43, 0, 1, 0, 1, 0]);
    for (offset, value) in [(9, x), (11, y), (13, w), (15, h), (18, jpeg.len() as u16)] {
        packet[offset..offset + 2].copy_from_slice(&value.to_be_bytes());
    }
    let mut part = 1;
    while !jpeg.is_empty() {
        let start = if part == 1 { 20 } else { 5 };
        let count = jpeg.len().min(packet.len() - start);
        packet[4] =
            part | 32 | if part == 1 { 128 } else { 0 } | if count == jpeg.len() { 64 } else { 0 };
        packet[start..start + count].copy_from_slice(&jpeg[..count]);
        packet[start + count..].fill(0);
        report(out, &packet)?;
        jpeg = &jpeg[count..];
        part += 1;
    }
    Ok(())
}
pub struct Keypad(File);
impl Keypad {
    pub fn open() -> io::Result<Self> {
        let path = keypads()?
            .into_iter()
            .next()
            .ok_or(io::ErrorKind::NotFound)?;
        let mut file = OpenOptions::new().read(true).write(true).open(&path)?;
        if !keypads()?.contains(&path) {
            return Err(io::ErrorKind::NotFound.into());
        }
        for key in [161, 162] {
            let mut init = [0; 20];
            init[..7].copy_from_slice(&[17, 255, 11, 59, 1, key, 3]);
            report(&mut file, &init)?;
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(Self(file))
    }
    pub fn reader(&self) -> io::Result<Reader> {
        Ok(Reader(self.0.try_clone()?, Decoder::default()))
    }
    pub fn display(&mut self, region: Region, jpeg: &[u8]) -> io::Result<()> {
        write_image(&mut self.0, region, jpeg)
    }
    pub fn color(&mut self, index: u8, color: [u8; 3]) -> io::Result<()> {
        let img = image::RgbImage::from_pixel(118, 118, image::Rgb(color));
        self.display(Region::key(index)?, &encode(&img)?)
    }
}
pub struct Reader(File, Decoder);
impl Reader {
    pub fn read(&mut self) -> io::Result<Vec<Event>> {
        let mut buf = [0; 4096];
        let n = self.0.read(&mut buf)?;
        if n == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(self.1.decode(&buf[..n]))
    }
}
pub fn encode(img: &image::RgbImage) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut bytes, 85)
        .encode_image(img)
        .map_err(io::Error::other)?;
    Ok(bytes)
}
/// Decode bounded GIF input into JPEG frames with their display durations.
pub fn animation(data: &[u8], region: Region) -> io::Result<Vec<(Vec<u8>, Duration)>> {
    region.validate()?;
    if data.len() > 16 * 1024 * 1024 {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut decoder = GifDecoder::new(io::Cursor::new(data)).map_err(io::Error::other)?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(16777216);
    decoder.set_limits(limits).map_err(io::Error::other)?;
    let mut frames = Vec::new();
    for f in decoder.into_frames() {
        if frames.len() >= 256 {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        let f = f.map_err(io::Error::other)?;
        let (n, d) = f.delay().numer_denom_ms();
        let img = image::DynamicImage::ImageRgba8(f.into_buffer())
            .resize_exact(
                region.2.into(),
                region.3.into(),
                image::imageops::FilterType::Triangle,
            )
            .into_rgb8();
        let bytes = encode(&img)?;
        if bytes.len() > 65535 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        frames.push((bytes, Duration::from_millis(u64::from((n / d).max(10)))));
    }
    Ok(frames)
}
impl Reader {
    pub fn ready(&self, timeout: Duration) -> io::Result<bool> {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};
        let mut fds = [PollFd::new(&self.0, PollFlags::IN)];
        let limit = Timespec::try_from(timeout).map_err(io::Error::other)?;
        Ok(poll(&mut fds, Some(&limit))? > 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edges_and_navigation() {
        let mut d = Decoder::default();
        let grid = [19, 255, 2, 0, 0, 1, 1, 9, 0];
        assert_eq!(
            d.decode(&grid),
            [
                Event::Button(Button::Grid(0), true),
                Event::Button(Button::Grid(8), true)
            ]
        );
        assert!(d.decode(&grid).is_empty());
        for (code, key) in [(161, Button::Previous), (162, Button::Next)] {
            let nav = [17, 255, 11, 0, 1, code, 2];
            assert_eq!(d.decode(&nav), [Event::Button(key, true)]);
            assert!(d.decode(&nav).is_empty());
            assert_eq!(
                d.decode(&[17, 255, 11, 0, 0, 0]),
                [Event::Button(key, false)]
            );
        }
        assert!(d.decode(&grid).is_empty());
        assert_eq!(
            d.decode(&[19, 255, 2, 0, 0, 1, 9]),
            [Event::Button(Button::Grid(0), false)]
        );
    }
    #[test]
    fn truncated_input() {
        let mut d = Decoder::default();
        for n in 0..7 {
            assert!(d.decode(&[19, 255, 2, 0, 0, 1, 3][..n]).is_empty());
        }
        for v in 10..=255 {
            assert!(d.decode(&[19, 255, 2, 0, 0, 1, v]).is_empty());
        }
    }
    #[test]
    fn packet_boundaries() -> io::Result<()> {
        for index in 0..9 {
            for len in [1, 4075, 4076, 8165, 8166, 65535] {
                let mut reports = vec![];
                let bytes = vec![117; len];
                write_image(&mut reports, Region::key(index)?, &bytes)?;
                assert_eq!(&reports[..4], &[20, 255, 2, 43]);
                assert_eq!(reports[4], if len <= 4075 { 225 } else { 161 });
                assert_eq!(
                    &reports[9..11],
                    &(23 + 158 * u16::from(index % 3)).to_be_bytes()
                );
                assert_eq!(
                    &reports[11..13],
                    &(6 + 158 * u16::from(index / 3)).to_be_bytes()
                );
                assert_eq!(&reports[13..18], &[0, 118, 0, 118, 0]);
                assert_eq!(&reports[18..20], &(len as u16).to_be_bytes());
                let mut payload = vec![];
                let (packets, remainder) = reports.as_chunks::<4095>();
                assert!(remainder.is_empty());
                for (i, p) in packets.iter().enumerate() {
                    assert_eq!(p[4] & 31, (i + 1) as u8);
                    assert_eq!(p[4] & 64 != 0, (i + 1) * 4095 == reports.len());
                    payload.extend_from_slice(&p[if i == 0 { 20 } else { 5 }..]);
                }
                assert_eq!(payload[..len], bytes);
                assert!(payload[len..].iter().all(|&v| v == 0));
            }
        }
        Ok(())
    }
    #[test]
    fn invalid_images() {
        assert!(Region::key(9).is_err());
        for n in [0, 65536] {
            assert!(write_image(&mut vec![], Region::SCREEN, &vec![0; n]).is_err());
        }
        assert!(write_image(&mut [0u8; 20].as_mut_slice(), Region::SCREEN, &[1]).is_err());
        assert!(animation(b"bad gif", Region::SCREEN).is_err());
    }
    #[test]
    fn dial() {
        for (code, value, delta, high_res, wheel) in [
            (6, 1, 1, 120, false),
            (8, -1, -1, -120, true),
            (11, 15, 1, 15, true),
            (12, -240, -2, -240, false),
            (7, 2, 2, 240, false),
            (9, 17, 1, 17, false),
        ] {
            assert_eq!(
                dial_event(evdev::InputEvent::new(2, code, value)),
                Some(Event::Rotation {
                    wheel,
                    delta,
                    high_res
                })
            );
        }
    }
}

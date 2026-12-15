# LogiLinux for Rust

This branch provides a native Linux Rust crate for the MX Creative Console.
Build and test with `cargo test -p logilinux`. First-party Rust forbids unsafe
code. The crate does not link the previous C++ library.

- `keypads()` identifies USB 046d:c354 in sysfs. `Keypad::open()` initializes
  the first device. Use one `Reader` for polling and button state transitions.
- `Region::key(index)` selects an individual 118×118 LCD by index from 0 to 8.
  `Region::SCREEN` covers the 434×434 grid. Use `display` for JPEGs,
  `color` for solid keys and `Playback` for cancellable GIF playback.
  Call `advance` on the display worker and schedule the returned deadline.
- `dialpads()` opens matching 046d:bc00 evdev interfaces.
  Pass events from `fetch_events()` to `dial_event` for button, wheel and
  dial updates. Rediscover after disconnect. The device owner controls
  exclusive grabs through the safe evdev API.

## Credits and legacy clients

The hardware protocol is based on [LogiLinux](https://github.com/logilinux/logilinux).
For the C++ library, command-line tools and examples used by the Python SDK,
see [the legacy revision](https://github.com/abishekmuthian/logilinux/tree/fde614adc682341881f659b858070284ebd8eda6).

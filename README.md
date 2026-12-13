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

## Legacy implementation

The original sources remain available for existing SDK consumers while
hardware parity is verified. The following documentation covers C++ only.

# LogiLinux - Logitech Device Library for Linux

A C++ library and tools for interfacing with Logitech Creator devices on Linux, including the MX Dialpad and MX Keypad. This was made for LauzHack 2025.

## What is This?

LogiLinux provides a clean C++ library (liblogilinux) for working with Logitech input devices on Linux. It handles device discovery, event monitoring, and provides a type-safe API for building applications.

## Fork-Specific Reconnect Fixes

This fork includes MX Keypad disconnect and reconnect fixes that are not
currently present in the [upstream LogiLinux repository](https://github.com/logilinux/logilinux).
They are used by [Logimap](https://github.com/abishekmuthian/logimap) to keep
the keypad working when it is unplugged, reattached, or moved between machines
with a KVM switch.

The fork adds:

- Dynamic `/dev/hidraw*` discovery instead of checking only device numbers
  0–19.
- Fresh device discovery on each `findDevice()` or `findDevices()` call, so a
  reconnect does not reuse an object containing stale file descriptors.
- Explicit handling of poll errors, hangups, invalid descriptors, end-of-file,
  and permanent read errors. This stops the monitor worker instead of leaving
  it in a high-CPU loop after disconnection.
- Safe cleanup of monitor workers even when they have already stopped.
- A synchronized MX Keypad monitoring lifecycle that joins a completed worker
  before starting its replacement. This prevents `std::terminate()` and
  `SIGABRT` when reconnecting after a KVM switch.
- A native regression test covering repeated monitor restarts after the device
  path disappears.

The fixes are recorded in commits `9d26fe3` and `de353f1` on this fork's
`master` branch.

## Quick Start

### Building

```bash
./build.sh
```

Or manually:

```bash
mkdir build && cd build
cmake ..
make -j$(nproc)
```

Run the native regression tests with:

```bash
ctest --test-dir build --output-on-failure
```

### Running Examples

```bash
sudo ./build/examples/dialpad-example
sudo ./build/examples/mx-keypad-example  
sudo ./build/examples/volume-example
```

## Key Discovery

The MX Dialpad works as a standard Linux input device and sends events through the input subsystem. When you rotate the dial, it sends:

- REL_HWHEEL (axis 6): Low-resolution steps (1-6 units per tick)
- REL_MISC (axis 12): High-resolution angle (120 units per degree)
- Positive values = clockwise, negative = counter-clockwise

## Using the Library

### Simple Example

```cpp
#include <logilinux/logilinux.h>
#include <logilinux/events.h>

void onEvent(LogiLinux::EventPtr event) {
    if (auto rotation = std::dynamic_pointer_cast<LogiLinux::RotationEvent>(event)) {
        std::cout << "Rotated: " << rotation->delta << " steps" << std::endl;
    }
    if (auto button = std::dynamic_pointer_cast<LogiLinux::ButtonEvent>(event)) {
        std::cout << "Button " << button->button_code << (button->pressed ? " pressed" : " released") << std::endl;
    }
}

int main() {
    LogiLinux::Library lib;
    auto device = lib.findDevice(LogiLinux::DeviceType::DIALPAD);  // or MX_KEYPAD

    device->setEventCallback(onEvent);
    device->startMonitoring();

    return 0;
}
```

Compile with:

```bash
g++ -std=c++17 myapp.cpp $(pkg-config --cflags --libs logilinux)
```

See `lib/README.md` for full API documentation.

## Prerequisites

```bash
sudo apt-get install build-essential cmake libudev-dev
sudo dnf install gcc-c++ cmake libudev-devel
sudo pacman -S base-devel cmake systemd
```

## Permissions

To avoid using sudo:

```bash
sudo bash -c 'cat > /etc/udev/rules.d/99-logitech.rules << EOF
SUBSYSTEM=="hidraw", KERNEL=="hidraw*", ATTRS{idVendor}=="046d", ATTRS{idProduct}=="bc00", MODE="0666"
EOF'

sudo udevadm control --reload-rules
sudo udevadm trigger
```

## Supported Devices

### MX Dialpad
- Model: Logitech MX Dialpad  
- Vendor ID: `046d` (Logitech)
- Product ID: `bc00`
- Features: Rotation, button press, high-resolution scrolling
- Protocol: HID++ 4.5

### MX Keypad
- Model: Logitech MX Creative Console / MX Keypad
- Vendor ID: `046d` (Logitech) 
- Features: 9 programmable LCD buttons, navigation buttons
- Capabilities: Button events, LCD image display, JPEG upload

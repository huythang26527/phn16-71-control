# Hardware interface notes

PHN16-71 Control uses the WMI interface exposed by the firmware on the Acer Predator Helios Neo 16. The supported target is the PHN16-71 with BIOS V1.20. Hardware settings are written only after the application checks the model and BIOS.

| Area | Supported controls |
| --- | --- |
| Performance | Power modes for AC and battery use |
| Cooling | Automatic, maximum, and custom fan control, plus CPU and GPU fan speed readings |
| Lighting | Keyboard backlight brightness and four-zone lighting presets |
| Power and input | Charge limit, power-off USB charging, boot sound, keyboard backlight timeout, and device sticky keys |
| Graphics | Optimus, automatic selection, and discrete GPU mode. Restart Windows after a mode change. |

Avoid changing the same settings from two utilities at once. For initial use, run the `status` command to read the current configuration. The release tests cover software behavior. Firmware behavior needs verification on the supported device.

The implementation is based on observations of the supported device. Method names and identifiers were cross-checked against [Linuwu-Sense](https://github.com/0x7375646F/Linuwu-Sense), a separate GPL-3.0 project.

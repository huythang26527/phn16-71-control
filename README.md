# PHN16-71 Control

An independent Windows utility for the **Acer Predator Helios Neo 16 (PHN16-71, BIOS V1.20)**. This project is unaffiliated with Acer. The executable is named `predator-lite.exe`.

The utility uses the Windows WMI interface to read and change fan, performance, lighting, battery, and GPU settings on the supported device. The graphical app requests administrator access. GPU mode changes take effect after a restart.

## Build from source

On 64-bit Windows, install stable Rust with the `x86_64-pc-windows-msvc` toolchain, Visual Studio Build Tools with **Desktop development with C++**, and a Windows SDK that includes `rc.exe`.

```powershell
cargo test --locked
cargo build --release --locked
```

From an elevated PowerShell, run `.\target\release\predator-lite.exe status` to read current settings. Run the executable without arguments to open the window and tray, or use `help` to list the CLI commands.

## Installation and startup

Use `.\scripts\build-release.ps1 -OutputDirectory <new-directory>` to build a ZIP with the optional installer, license notices, and a separate SHA-256 manifest. When you have a trusted Authenticode certificate, pass its thumbprint with `-SigningThumbprint`.

The installer uses `Program Files\PredatorLite` and follows the Windows PowerShell execution policy. To run the installed application with administrator privileges at sign-in, explicitly run `Install.ps1 -EnableAutostart` from an elevated PowerShell. You can remove that task with the installed `autostart-task.ps1 -Uninstall` helper. Use the portable copy from a folder you control if you prefer to start it manually.

**Use one controller at a time.** Acer PredatorSense and PHN16-71 Control manage the same fan, performance, and keyboard lighting settings. If both run, including in the background, either can overwrite changes made by the other. The release includes `disable-predatorsense.ps1` and `restore-predatorsense.ps1` for switching between the utilities.

When updating PHN16-71 Control, replace your existing copy in place and keep a single startup entry.

## Compatibility and licensing

See the [hardware notes](docs/wmi_protocol.md) for supported settings and protocol attribution. The project is licensed under the [MIT License](LICENSE).

# Windows ARM64

This page is for Windows on ARM, such as Snapdragon laptops. There is no native ARM64 build in the releases yet, so you have two choices.

| Choice | Effort | Speed |
|--------|--------|-------|
| Use the x64 build | Quick | Runs through emulation, so it is slower |
| Build from source | More setup | Native speed |

## Choice 1: use the x64 build

Windows 11 on ARM runs x64 programs through built-in emulation. The install script knows this. On an ARM64 computer it installs the x64 build for you.

```powershell
iwr -UseBasicParsing https://raw.githubusercontent.com/winnyboy5/takewhale-core/main/install.ps1 | iex
```

The script says "ARM64 Windows: installing the x86_64 build (runs under emulation)". The rest works as on [Windows x64](./windows-x64.md).

## Choice 2: build from source

1. Install Rust:

   ```powershell
   winget install Rustlang.Rustup
   ```

2. Install Visual Studio Build Tools. Pick the "Desktop development with C++" workload and include the ARM64 build tools.

   ```powershell
   winget install Microsoft.VisualStudio.2022.BuildTools
   ```

3. Add the ARM64 Rust target:

   ```powershell
   rustup target add aarch64-pc-windows-msvc
   ```

4. Get the code and build both programs. The repository picks the right Rust version by itself, from `rust-toolchain.toml`.

   ```powershell
   git clone https://github.com/winnyboy5/takewhale-core.git
   cd takewhale-core
   cargo build --release --locked --target aarch64-pc-windows-msvc --bin takewhale --bin takewhale-server
   ```

5. Copy the programs to a folder and add it to your user PATH:

   ```powershell
   $dest = "$env:LOCALAPPDATA\Takewhale\bin"
   New-Item -ItemType Directory -Force -Path $dest | Out-Null
   Copy-Item target\aarch64-pc-windows-msvc\release\takewhale.exe $dest
   Copy-Item target\aarch64-pc-windows-msvc\release\takewhale-server.exe $dest
   $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
   [Environment]::SetEnvironmentVariable("Path", "$userPath;$dest", "User")
   ```

6. Open a new terminal and check:

   ```powershell
   takewhale --version
   ```

> **Note:** This native build is not tested by the project's CI. Please report problems on [GitHub Issues](https://github.com/winnyboy5/takewhale-core/issues).

For general build help, see [Build from Source](./from-source.md).

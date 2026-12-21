# Windows x64

This page shows how to install Takewhale on 64-bit Windows 10 or 11 with an Intel or AMD chip. For other ways to install, see [Install Takewhale](./README.md).

## Quick install

Open PowerShell and run:

```powershell
iwr -UseBasicParsing https://raw.githubusercontent.com/winnyboy5/takewhale-core/main/install.ps1 | iex
```

The script:

1. finds the newest release,
2. downloads `takewhale-<version>-x86_64-windows.zip`,
3. unpacks `takewhale.exe` and `takewhale-server.exe` into `%LOCALAPPDATA%\Takewhale\bin`,
4. adds that folder to your user PATH.

Open a new terminal afterwards, then check:

```powershell
takewhale --version
```

To pick the version yourself, run the script with the `-Version` option:

```powershell
& ([scriptblock]::Create((iwr -UseBasicParsing https://raw.githubusercontent.com/winnyboy5/takewhale-core/main/install.ps1).Content)) -Version 0.9.0-rc.1
```

> **Tip:** Use the `-Version` form if the plain script fails to find the right release. The newest release on the page can be a desktop app release.

## Install from the archive

1. Download the archive:

   ```powershell
   $url = "https://github.com/winnyboy5/takewhale-core/releases/download/v0.9.0-rc.1/takewhale-0.9.0-rc.1-x86_64-windows.zip"
   Invoke-WebRequest -Uri $url -OutFile takewhale.zip
   ```

2. Check the download. Compare the hash with the one in the matching `.sha256` file on the release page:

   ```powershell
   Get-FileHash takewhale.zip -Algorithm SHA256
   ```

3. Unpack it into a folder of your own:

   ```powershell
   $dest = "$env:LOCALAPPDATA\Takewhale\bin"
   Expand-Archive takewhale.zip -DestinationPath $dest -Force
   ```

4. Add the folder to your user PATH:

   ```powershell
   $userPath = [Environment]::GetEnvironmentVariable("Path", "User")
   [Environment]::SetEnvironmentVariable("Path", "$userPath;$dest", "User")
   ```

5. Open a new terminal and check:

   ```powershell
   takewhale --version
   ```

## Package managers

Takewhale is not on Chocolatey, winget or Scoop yet. Use the script or the archive.

## Desktop app

The desktop app comes as an NSIS installer (`.exe`) or an MSI. Both put their install folder at the front of your user PATH, so `takewhale` works in a new terminal. Uninstalling removes only that entry.

The builds are not signed yet. SmartScreen shows "Windows protected your PC". Choose **More info**, then **Run anyway**. See [Desktop App](../guides/desktop-app.md#install-the-app).

## Tab completion in PowerShell

Add the completion script to your PowerShell profile:

```powershell
New-Item -ItemType Directory -Force -Path (Split-Path $PROFILE) | Out-Null
takewhale completions powershell | Out-File -Append -Encoding utf8 $PROFILE
```

Open a new PowerShell window to use it.

## Long paths

Deep folder trees can pass Windows' old 260-character path limit. To lift the limit, run this once in PowerShell as Administrator:

```powershell
New-ItemProperty -Path "HKLM:\SYSTEM\CurrentControlSet\Control\FileSystem" -Name "LongPathsEnabled" -Value 1 -PropertyType DWORD -Force
```

## Troubleshooting

**"takewhale is not recognized".** Open a new terminal first, because PATH changes only reach new windows. Then check that the folder is on your PATH:

```powershell
$env:Path -split ';' | Select-String Takewhale
```

**An older `takewhale.exe` runs instead of the new one.** Windows searches the system PATH before your user PATH. Find every copy:

```powershell
where.exe takewhale
```

Remove or rename the older copy.

For more help, see [Troubleshooting](../guides/troubleshooting.md).

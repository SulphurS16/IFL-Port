# Install, update and uninstall

[Back to the main page](../README.md)

## What you need

- Windows 10 or 11, 64-bit.
- A graphics card with Vulkan 1.3 and a current driver. See [System requirements](requirements.md).
- Your own copy of inFAMOUS First Light for PS4 with update 1.04, with its files decrypted.
- About 1 GB of free disk space for prepared shaders, saves and backups.

Every release of the game works in the same way.

| Release | Number |
| --- | --- |
| America | CUSA00575 |
| Europe | CUSA00897 |
| Japan | CUSA00996 |
| Asia | CUSA01064 |

The update can be merged into the game's folder or lie beside it in a folder of its own, such as `CUSA00575-patch`. Add-ons you own are found in the same place.

## Install

The easiest way is the [Reshelve Launcher](https://github.com/SulphurS16/Reshelve-Launcher), one launcher for all my ports. It installs this one and keeps it up to date. By hand it goes like this.

1. Download `IFL-Port-<version>.zip` from the [latest release](https://github.com/SulphurS16/IFL-Port/releases/latest).
2. Unzip it into a folder of its own, for example `C:\Games\First Light`.
3. Start `ifl-launcher.exe`. If Windows says "Windows protected your PC", click **More info**, then **Run anyway**. The programs are not signed.
4. Choose your game folder. The launcher checks it and says what is missing.
5. Click **Prepare Shaders** and wait until they are ready. It takes a few minutes and is needed once, and again after a new graphics driver. Without it the game may stutter.
6. Click **Play**.

If the launcher says that `ifl.exe` is missing, antivirus software such as Windows Defender may have removed it. Allow the file there and unzip the whole download again.

## Update

The launcher offers a new version when there is one. You can also unzip the new version over the old one. Settings and saves stay.

## Uninstall

Click **Uninstall** in the launcher. It asks what to keep. Your game is never touched.

## Where things are

Settings, saves and their backups are in `%APPDATA%\IFL`. Prepared shaders and logs are in `%LOCALAPPDATA%\IFL`.

To keep everything in one place, put an empty file named `portable.txt` beside `ifl.exe`. All of it then goes into the folder `user` there.

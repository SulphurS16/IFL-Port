inFAMOUS First Light Port @VERSION@
An unofficial PC port of inFAMOUS First Light (Sucker Punch, PS4, 2014). It
plays your own copy of the game. Nothing of the game is included.


PLAY
1. Unzip everything into a folder of its own, not into Program Files.
2. Start ifl-launcher.exe.
3. Choose your game folder.
4. Press Prepare Shaders and wait until they are ready.
5. Press Play.

Windows may warn about an unknown program. Choose "More info" and "Run anyway".
If the launcher says that ifl.exe is missing, antivirus software such as Windows
Defender may have removed it. Allow it there and unzip everything again.
To check your download, compare its SHA-256 with the one on the release page.
    certutil -hashfile IFL-Port-@VERSION@.zip SHA256

Preparing the shaders takes a few minutes on a fast PC and longer on others. It
is needed once, and again after a new graphics driver. You can play without it,
but the game may stutter then.


THE GAME
Your own copy of any release of the game with its newest update, 1.04, with its
files decrypted. That is CUSA00575 (America), CUSA00897 (Europe), CUSA00996
(Japan) or CUSA01064 (Asia). The update can be merged into the game's folder or
lie beside it in a folder of its own, such as CUSA00575-patch. Add-ons you own
are found in the same place. The launcher checks the files and says what is
missing. The port decrypts nothing.
Only the American release could be tried so far.


YOUR PC
Windows 10 or 11
A processor with four cores or more, Intel Core from 2013 on or AMD Ryzen
A graphics card with Vulkan 1.3 and 6 GB, with a current driver
16 GB of memory


CONTROLS
Controllers work by cable or Bluetooth, plugged in at any time. Every key and
button can be changed. These are the keys at first.
  W A S D         move                    Space           jump, held to glide
  Mouse           camera                  Shift           dash, light speed
  Left button     main attack             F               melee
  Right button    zoom                    T               melee finisher
  R, middle one   heavy attack            E               drain neon, interact
  Q               stasis                  X               Neon Singularity
  Tab             ping                    G               start missions, races
  Alt+Enter       window or whole screen  Esc             pause


GOOD TO KNOW
- All settings are in the launcher and in the game. There, F1 (triangle, Y on
  an Xbox controller) opens them on the title screen and in the options.
- DLSS needs a file from NVIDIA. The port offers to download it when you choose
  DLSS.
- FSR and XeSS need Microsoft's Visual C++ Runtime, which most PCs have. Without
  it the port doesn't offer them.
- Settings and saves with their backups are in %APPDATA%\IFL, what the port
  prepares and its logs in %LOCALAPPDATA%\IFL. With a file named portable.txt
  beside ifl.exe all of it is in the folder user there.
- To update by hand, unzip the new version over the old one.
- Uninstall in the launcher takes the port off your PC. Your game stays.


TESTED
@TESTED@


The port is free software under the GNU General Public License, version 3 or
later, with an added permission for DLSS and XeSS. That is for its own code, not
for the game. All licenses are in the folder licenses. The source code is at
github.com/SulphurS16/IFL-Port. The port is not affiliated with Sony Interactive
Entertainment or Sucker Punch Productions.

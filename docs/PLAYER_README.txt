inFAMOUS First Light - an unofficial PC port, version @VERSION@
===============================================================

A PC port of Sucker Punch's inFAMOUS First Light for PS4 (2014). It plays your
own copy of the game: the game's own code runs on your processor as it is, and
everything around it (graphics, sound, controls, saves, settings) is new and
made for the PC. Nothing of the game is included.

Not affiliated with, endorsed or sponsored by Sony Interactive Entertainment,
Sucker Punch Productions or any other rights holder.


What you need
-------------
- Your own copy of the American version, CUSA00575, with its update 1.04,
  dumped from your PS4 and decrypted with your own tools: two folders, the
  game's and the update's (about 16 GB), or both put together in one. The port
  decrypts nothing, and other versions don't work.
- Windows 10 or 11, 64-bit.
- A graphics card with Vulkan 1.3 and 6 GB of memory or more, and a current
  driver for it. Less memory may do at a lower resolution; nobody has tried.
- A processor with AVX and at least four cores, and 16 GB of memory.


Getting started
---------------
1. Unzip the whole download into a folder of its own, for example
   C:\Games\First Light. Not into "Program Files".
2. Start ifl-launcher.exe. Windows may say that it protected your PC, because
   the program isn't signed by a company it knows: choose "More info", then
   "Run anyway". (That it is the right file, the SHA-256 on the page you
   downloaded it from tells.)
3. It asks for the folder of your game, checks what is in it and says plainly
   what is missing or wrong. Then it chooses settings that suit your PC and
   offers shortcuts.
4. Play. While you look round, the launcher has your graphics driver make what
   the game needs of it; the line at the bottom says how far it is. That takes
   a minute or two, once, and again after a new graphics driver. You can play
   before it is done; until then the game can stand still for a moment where
   something is seen for the first time.

An update: unzip the new version over the old one, or into a new folder.
Settings and saves aren't in it and stay as they are.


Settings
--------
On the title screen and on the pause menu's page of options, F1 (triangle, or Y
on an Xbox controller) opens the PC settings: display, graphics, mouse, keys,
controller, sound, saves, interface. Each row says what it does; nearly all act
at once. The few the game must know before it starts are in the launcher too.

NVIDIA DLSS needs an RTX card and NVIDIA's own file nvngx_dlss.dll, which isn't
included: put it into the folder "upscalers" and choose it as Edge Smoothing.
AMD FSR and Intel XeSS are there as they are.


Controls
--------
Controllers by cable or Bluetooth, plugged in at any time: nothing to install.
The buttons on the screen are those of what you use.

Keyboard and mouse (all of it can be changed):
  W A S D         move                    Space           jump, held: glide
  mouse           camera                  Shift           dash, light speed
  Left button     main attack             F               melee
  Right button    aim                     T               melee finisher
  R, middle one   heavy attack            E               drain neon, interact
  Q               stasis                  X               Neon Singularity
  Tab             ping                    G               start a mission, race
                                          Esc             pause
In menus: point and click, wheel to scroll, right button to go back.
Alt+Enter or F11 changes between a window and the whole screen.


Saves, settings, logs
---------------------
- Settings: %APPDATA%\IFL\settings.ini, with every option explained; it may be
  changed while the game runs. Saves and their backups are there as well, or
  the saves in a folder you choose in the game.
- What the game prepares, and logs: %LOCALAPPDATA%\IFL. Logs hold no names and
  no personal folders.
- A file named portable.txt beside ifl.exe (empty is enough) keeps all of it in
  a folder "user" there instead.
- The launcher backs saves up and brings backups back, imports saves (decrypted
  ones, from a PS4 or elsewhere), and takes everything off the PC again if
  you want.


When something is wrong
-----------------------
The launcher says why the game stopped and what to do. Under Help it has:
- safe mode: one start with settings as on a PS4, yours stay as they are;
- a check of the game's files, if you like of every byte;
- new settings; the logs.
When you report a problem, send the log of the time it happened (the newest
file under "Open the logs").


Tested, and not tested
----------------------
@TESTED@


License
-------
The port is free software under the GNU General Public License,
version 3 or later, which covers the port's own
code only, not the game. Its text and those of the software it uses are in the
folder "licenses".

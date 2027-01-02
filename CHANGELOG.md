# Changelog

What changed for players, newest first.

## 0.1.3

- Sparks, glass and debris bounce off the ground again and lie about. Since the first release they fell through it.
- Explosions, smoke and fire cost the graphics card about a quarter less again and look the same. This isn't tested on smaller cards yet.
- RX 7000 and 9000 cards draw with much shorter shaders, about a third as long in AMD's own compiler. AMD players are asked to prepare their shaders once more. This couldn't be tested on such a card yet.
- New settings for the dead zones of the left and the right stick.
- Menu pages, boxes and texts that slide move in the Frames In Between too.
- There's twice the room for what is drawn in a frame, which matters with Shadow Distance and Detail Distance at 300 %.
- When the FPS fall far, the log says what the graphics card was busy with and what the game waited for.

## 0.1.2

- The open city runs faster. On the test PC that is about 15 % more FPS, on a rooftop and while running and dashing.
- Smoke, dust and sparks cost the graphics card about half as much and look the same. That helps most in fights and with the Neon Singularity. This isn't tested on smaller cards yet.
- The Neon Singularity's shaders are ready before it begins. On a new install some fifty of them were still made in the middle of it.
- The Neon Singularity had one long frame every second. On the test PC it took 16 to 17 ms and takes 10 to 14 now.
- People and enemies no longer look for new ways around everything an attack throws about in nearly every frame.
- Subtitles no longer vanish early. At high FPS a line could lose its subtitle at once or halfway through.
- NVIDIA Reflex can no longer hold the game at about 64 FPS when the graphics card is at its limit.
- With a limit set in RivaTuner or the NVIDIA app the game reaches that limit on a busy PC too. This isn't tested with the two themselves yet.

## 0.1.1

- The game starts when NVIDIA's driver refuses DLSS. It asks the driver again, and FSR takes over if DLSS stays off.
- The screen should no longer stay black on Intel Arc cards. This couldn't be tested on such a card yet.
- AMD and Intel cards with 8 GB no longer rely on a driver feature that fails on RX 9070 cards. This isn't tested on one either.
- The game no longer freezes when a sound device drops out for a moment.
- No sounds get lost on a device that reports more speakers than are connected.
- XeSS is as sharp as the game's own picture now.
- Loading screens keep to your frame rate limit too.
- Frames In Between stay smooth with a limit set in RivaTuner or the NVIDIA app.
- The last fight shows your own key or button. It only showed a finger on a touchpad before.
- The launcher says when the game's program is missing, for example because Windows Defender removed it.
- When the game ends without a word, its log says how it ended and what Windows knows about it.
- Updates and the DLSS download try a second way when the first one fails.

## 0.1.0

- The first release.
- The launcher has a button to the Reshelve Launcher, one launcher for all my ports.

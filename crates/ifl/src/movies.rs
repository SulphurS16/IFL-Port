//! Movies. The engine's player stays as it is; making pictures of their H.264 data is to be ours. Until it is, a movie that should
//! play ends with an error the engine knows how to take, and the log says so.

use crate::say;
use host::{for_game, ours};

// SAFETY: the engine's own objects.
for_game! {
    /// Makes a decoder for a movie. False: it can't be played.
    fn make_decoder(player: *mut usize, movie: usize) -> u64 {
        unsafe { *player.add(0x10) = movie };
        say!("a movie should play now: not there yet");
        0
    }
}
ours! {
    make_decoder: 0x2f7f00, fn(*mut usize, usize) -> u64, make_decoder;
}

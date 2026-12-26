//! What was let go, until nothing names it any more.
//!
//! A recording names buffers and images by bare handles, and it may be sent long after it was made: it waits for others before it, those for programs that
//! are made for the first time; and a frame's are sent again for the pictures after it. So what is dropped rests until every recording begun before that was
//! sent for the last time, or thrown away, and the device is done with all of them, on both of its queues. (After another port of the author's, which
//! found pictures between frames in wild colours, or black, wherever something was made for the first time. Until 2026-12-24 it rested here for eight
//! submissions more on each queue, which go by in less than two frames where pictures between are shown.)

use parking_lot::Mutex;
use std::collections::{BTreeMap, VecDeque};
use std::time::{Duration, Instant};

/// A recording that isn't sent for this long holds nothing back any more.
const LOST: Duration = Duration::from_secs(30);
/// Of the two queues (`Lane`).
type Two = [u64; 2];

pub(crate) struct Rest<G>(Mutex<Inner<G>>);
struct Inner<G> {
    /// Recordings begun, counted; those that will still be sent, and since when they are there.
    begun: u64,
    open: BTreeMap<u64, Instant>,
    /// Dropped while some of the first so many recordings were open; the submissions it stays for at least.
    waits: VecDeque<(u64, Two, G)>,
    /// None of those is open: it goes once the device is done with these submissions.
    goes: VecDeque<(Two, G)>,
}

impl<G> Rest<G> {
    pub fn new() -> Rest<G> {
        Rest(Mutex::new(Inner { begun: 0, open: BTreeMap::new(), waits: VecDeque::new(), goes: VecDeque::new() }))
    }
    /// A recording is begun: its number.
    pub fn begin(&self) -> u64 {
        let mut i = self.0.lock();
        i.begun += 1;
        let n = i.begun;
        i.open.insert(n, Instant::now());
        n
    }
    /// It was sent for the last time (that submission is counted by now), or thrown away.
    pub fn end(&self, n: u64) {
        self.0.lock().open.remove(&n);
    }
    /// `g` is let go, and stays until the submissions `least` are over at least.
    pub fn put(&self, g: G, least: Two) {
        let mut i = self.0.lock();
        let begun = i.begun;
        i.waits.push_back((begun, least, g));
    }
    /// What nothing names any more, the device being done with the submissions `finished`; `submitted` tells how many there are by now. With it a
    /// recording that is waited for no longer.
    pub fn due(&self, submitted: impl FnOnce() -> Two, finished: Two, now: Instant) -> (Vec<G>, Option<u64>) {
        let mut guard = self.0.lock();
        let i = &mut *guard;
        // (All that are too old at once. One after another, half a minute each, the fifty of one frame held everything back for 25 minutes. After another port of the author's, db0dec4.)
        let mut lost = None;
        while !i.waits.is_empty()
            && let Some((&n, &since)) = i.open.first_key_value()
            && now.duration_since(since) > LOST
        {
            i.open.remove(&n);
            lost = Some(n);
        }
        let first = i.open.first_key_value().map(|x| *x.0);
        // (Asked behind `open`: what isn't there any more has its submission counted by now.)
        let sent = submitted();
        while i.waits.front().is_some_and(|w| first.is_none_or(|n| w.0 < n)) {
            let (_, least, g) = i.waits.pop_front().unwrap();
            i.goes.push_back(([least[0].max(sent[0]), least[1].max(sent[1])], g));
        }
        let mut over = Vec::new();
        while i.goes.front().is_some_and(|x| x.0[0] <= finished[0] && x.0[1] <= finished[1]) {
            over.push(i.goes.pop_front().unwrap().1);
        }
        (over, lost)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_not_sent_holds_what_it_names() {
        let (r, t) = (Rest::new(), Instant::now());
        let a = r.begin();
        r.put("named by a", [12, 3]);
        // Many submissions later it still isn't sent.
        assert_eq!(r.due(|| [500, 90], [500, 90], t), (vec![], None));
        // Sent as 501: over with that on both queues, not before.
        r.end(a);
        assert_eq!(r.due(|| [501, 91], [500, 91], t).0, Vec::<&str>::new());
        assert_eq!(r.due(|| [600, 99], [501, 90], t).0, Vec::<&str>::new());
        assert_eq!(r.due(|| [600, 99], [501, 91], t).0, vec!["named by a"]);
    }
    #[test]
    fn what_no_recording_names_goes_after_its_rest() {
        let (r, t) = (Rest::new(), Instant::now());
        r.put(1, [8, 0]);
        r.put(2, [9, 4]);
        // (A recording begun behind can't name them.)
        let _b = r.begin();
        assert_eq!(r.due(|| [5, 0], [7, 9], t).0, Vec::<i32>::new());
        assert_eq!(r.due(|| [5, 0], [8, 3], t).0, vec![1]);
        assert_eq!(r.due(|| [20, 9], [20, 4], t).0, vec![2]);
    }
    #[test]
    fn a_recording_never_sent_is_given_up() {
        let (r, t) = (Rest::new(), Instant::now());
        let a = r.begin();
        r.put('x', [6, 0]);
        assert_eq!(r.due(|| [5, 0], [100, 0], t), (vec![], None));
        assert_eq!(r.due(|| [5, 0], [100, 0], t + Duration::from_secs(20)), (vec![], None));
        assert_eq!(r.due(|| [5, 0], [100, 0], t + Duration::from_secs(31)), (vec!['x'], Some(a)));
    }
    #[test]
    fn a_whole_frame_never_sent_is_given_up_at_once() {
        let (r, t) = (Rest::new(), Instant::now());
        let all: Vec<_> = (0..50).map(|_| r.begin()).collect();
        r.put('x', [6, 0]);
        assert_eq!(r.due(|| [5, 0], [100, 0], t + Duration::from_secs(31)), (vec!['x'], all.last().copied()));
    }
}

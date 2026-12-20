//! Makes pictures of H.264 data. The work is done by FFmpeg's decoder in a file of its own (`tools/video.sh` builds it, `c/video.c` is
//! its door: five functions), which is loaded when the first movie plays. FFmpeg is LGPL: the file can be replaced by another build.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The library's name on this system.
pub const FILE: &str = if cfg!(windows) { "video.dll" } else if cfg!(target_os = "macos") { "libvideo.dylib" } else { "libvideo.so" };

#[repr(C)]
#[derive(Clone, Copy)]
struct Raw {
    plane: [*const u8; 3],
    row: [i32; 3],
    width: i32,
    height: i32,
    time: i64,
    whole_range: i32,
    matrix: i32,
}

type Open = unsafe extern "C" fn(i32) -> *mut Handle;
type Close = unsafe extern "C" fn(*mut Handle);
type Send = unsafe extern "C" fn(*mut Handle, *const u8, i32, i64) -> i32;
type Receive = unsafe extern "C" fn(*mut Handle, *mut Raw) -> i32;
#[repr(C)]
struct Handle {
    _its_own: [u8; 0],
}
struct Doors {
    open: Open,
    close: Close,
    send: Send,
    receive: Receive,
    reset: Close,
}
static DOORS: OnceLock<Result<Doors, String>> = OnceLock::new();

/// Loads the library from the first of these folders that has it.
pub fn load(folders: &[PathBuf]) -> Result<(), String> {
    DOORS.get_or_init(|| doors(folders)).as_ref().map(|_| ()).map_err(String::clone)
}
fn doors(folders: &[PathBuf]) -> Result<Doors, String> {
    let file = folders.iter().map(|f| f.join(FILE)).find(|f| f.is_file()).ok_or(format!("{FILE} is missing"))?;
    let l = sys::library::open(Path::new(&file)).ok_or(format!("{FILE} can't be loaded"))?;
    let door = |name: &str| l.place(name).ok_or(format!("{FILE} has no {name}"));
    // SAFETY: the functions of `c/video.c`, by their names.
    unsafe {
        Ok(Doors {
            open: std::mem::transmute::<usize, Open>(door("video_open")?),
            close: std::mem::transmute::<usize, Close>(door("video_close")?),
            send: std::mem::transmute::<usize, Send>(door("video_send")?),
            receive: std::mem::transmute::<usize, Receive>(door("video_receive")?),
            reset: std::mem::transmute::<usize, Close>(door("video_reset")?),
        })
    }
}

/// One plane of a picture: its rows, `row` bytes apart.
#[derive(Clone, Copy)]
pub struct Plane<'a> {
    data: &'a [u8],
    row: usize,
    width: usize,
}
impl<'a> Plane<'a> {
    pub fn rows(&self) -> impl Iterator<Item = &'a [u8]> + use<'a> {
        let w = self.width;
        self.data.chunks(self.row).map(move |r| &r[..w])
    }
}
/// A picture: brightness, and the two colours in half its size.
pub struct Picture<'a> {
    pub width: usize,
    pub height: usize,
    pub brightness: Plane<'a>,
    pub colors: [Plane<'a>; 2],
    /// What was given with its data.
    pub time: i64,
    /// Values from 0 to 255 instead of 16 to 235.
    pub whole_range: bool,
}

pub enum Next<'a> {
    Picture(Picture<'a>),
    /// More data first.
    NotYet,
    /// That was all.
    End,
}

pub struct Decoder {
    d: &'static Doors,
    h: *mut Handle,
}
// SAFETY: one thread at a time uses it (`&mut`).
unsafe impl std::marker::Send for Decoder {}
impl Decoder {
    /// `threads`: how many pictures are worked on at once.
    pub fn new(threads: usize) -> Result<Decoder, String> {
        let d = DOORS.get().ok_or("the movie library isn't loaded")?.as_ref().map_err(String::clone)?;
        // SAFETY: a plain call.
        let h = unsafe { (d.open)(threads as i32) };
        if h.is_null() { Err("no decoder can be made".into()) } else { Ok(Decoder { d, h }) }
    }
    /// All data of one picture; nothing: there is no more. False: pictures have to be taken first, then the same again.
    pub fn send(&mut self, data: &[u8], time: i64) -> Result<bool, String> {
        let p = if data.is_empty() { std::ptr::null() } else { data.as_ptr() };
        // SAFETY: the data is copied.
        match unsafe { (self.d.send)(self.h, p, data.len() as i32, time) } {
            0 => Ok(true),
            1 => Ok(false),
            e => Err(format!("movie data that can't be read ({e})")),
        }
    }
    /// The next picture, in the order they are shown.
    pub fn next(&mut self) -> Result<Next<'_>, String> {
        let mut r = Raw { plane: [std::ptr::null(); 3], row: [0; 3], width: 0, height: 0, time: 0, whole_range: 0, matrix: 0 };
        // SAFETY: filled by the library when it says so.
        match unsafe { (self.d.receive)(self.h, &mut r) } {
            0 => return Ok(Next::NotYet),
            1 => {}
            2 => return Ok(Next::End),
            e => return Err(format!("a picture that can't be made ({e})")),
        }
        let (w, h) = (r.width as usize, r.height as usize);
        let plane = |i: usize, w: usize, h: usize| {
            let row = r.row[i] as usize;
            // SAFETY: the library's planes, there until it is called again (which needs this borrow's end).
            Plane { data: unsafe { std::slice::from_raw_parts(r.plane[i], row * (h - 1) + w) }, row, width: w }
        };
        let half = (w.div_ceil(2), h.div_ceil(2));
        Ok(Next::Picture(Picture { width: w, height: h, brightness: plane(0, w, h), colors: [plane(1, half.0, half.1), plane(2, half.0, half.1)], time: r.time, whole_range: r.whole_range != 0 }))
    }
    /// From the beginning again.
    pub fn reset(&mut self) {
        // SAFETY: a plain call.
        unsafe { (self.d.reset)(self.h) }
    }
}
impl Drop for Decoder {
    fn drop(&mut self) {
        // SAFETY: nobody uses it any more.
        unsafe { (self.d.close)(self.h) }
    }
}

//! For development (`--tell-things`): what the engine finds to draw in a frame that a picture is made of, and what it leaves out.
//! A file of its own beside the picture, a line for each thing: its class, its place, the flags it goes by, how many shapes it gave. Then
//! everything that is there at all, by class, drawn or not. In the log: people that are made, come into the world and leave it, and bodies
//! the physics library takes for lost, each with the calls that led there.

use host::{for_game, ours};
use std::cell::Cell;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering::*};

pub static ON: AtomicBool = AtomicBool::new(false);
/// Whether this frame is one to tell of.
static NOW: AtomicBool = AtomicBool::new(false);
static LINES: Mutex<Vec<String>> = Mutex::new(Vec::new());
thread_local!(static GIVEN: Cell<u32> = const { Cell::new(0) });

/// A frame begins: is it one to tell of?
pub fn begin(wanted: bool) {
    static CONSTANTS: AtomicBool = AtomicBool::new(false);
    if ON.load(Relaxed) && !CONSTANTS.swap(true, Relaxed) {
        for at in (0x8223280u32..0x82235c0).step_by(16) {
            crate::say!("constant {at:x}: {:?} {:08x?}", get::<[f32; 4]>(host::at(at)), get::<[u32; 4]>(host::at(at)));
        }
    }
    NOW.store(wanted && ON.load(Relaxed), Relaxed);
}
/// The frame is written down.
pub fn end(name: &str) {
    if NOW.swap(false, Relaxed) {
        let mut l = std::mem::take(&mut *LINES.lock().unwrap());
        l.sort();
        l.push(String::new());
        l.extend(all_there());
        let _ = std::fs::write(crate::places::own().join(format!("{name}-things.txt")), l.join("\n"));
    }
}
fn get<T: Copy>(at: usize) -> T {
    // SAFETY: a field of an object of the engine's.
    unsafe { (at as *const T).read_unaligned() }
}
/// The number the engine has for an object's class.
fn class(o: usize) -> u32 {
    if o == 0 {
        return 0;
    }
    // SAFETY: the sixth function in every object's table gives it.
    unsafe {
        let f: usize = get(get::<usize>(o) + 0x28);
        std::mem::transmute::<usize, host::game_fn!(fn(usize) -> u32)>(f)(o)
    }
}

/// Words as the numbers they look like.
fn shown(l: &[u32]) -> String {
    let one = |w: &u32| {
        let f = f32::from_bits(*w);
        if *w == 0 { "0".into() } else if f.is_finite() && (1e-7..1e8).contains(&f.abs()) { format!("{f:.6}") } else { format!("{w:x}") }
    };
    l.iter().map(one).collect::<Vec<String>>().join(" ")
}
/// A thing gave a shape to draw (`between.rs`, which stands in the engine's functions for that).
pub fn gave() {
    if NOW.load(Relaxed) {
        GIVEN.set(GIVEN.get() + 1);
    }
}
/// A lamp on an object was offered for this frame's lists; `entry` and `place`: what they hold of it now, 0 when it was left out.
pub fn lamp(object: usize, lamp: usize, entry: usize, place: usize) {
    if !NOW.load(Relaxed) {
        return;
    }
    let (owner, of): (usize, usize) = (get(object + 0x88), get(lamp));
    let c = class(owner);
    let own = if c == 0x4b { format!("its own light {:.4?} {:02x?}, ", get::<[f32; 4]>(owner + 0x350), get::<[u8; 4]>(owner + 0x324)) } else { String::new() };
    let model = format!("the model's {:.3?} / {:.3?} by {:.3}, reach {:.3?}, mask {:x}", get::<[f32; 3]>(of + 0x7c), get::<[f32; 3]>(of + 0x88), get::<f32>(of + 0x94), get::<[f32; 2]>(of + 0xc4), get::<u32>(of + 0xcc));
    let is = if entry == 0 { "left out".to_string() } else { format!("kind {}, at {:.1?}, light {:.5?}, [{}], where [{}]", get::<u32>(entry + 0x2c), get::<[f32; 3]>(entry), get::<[f32; 3]>(entry + 0x10), shown(&get::<[u32; 44]>(entry)), shown(&get::<[u32; 20]>(place))) };
    LINES.lock().unwrap().push(format!("lamp of class {c:3x} owner {owner:x}: {is}; {own}{model}"));
}

/// The engine has a list for each class: in what is loaded of the world.
fn all_there() -> Vec<String> {
    let lists = host::at(0x8187ec0) + 0x18178;
    let mut l = Vec::new();
    for c in 0..0x200 {
        let mut o: usize = get(lists + c * 16);
        let mut n = 0;
        while o != 0 && n < 5000 {
            n += 1;
            // (Living things, 8 and what is made from it, and all with a thing to draw at the same place.)
            if (8..0x1c).contains(&c) {
                let t: usize = get(o + 0x328);
                let drawn = if t > 0x1_0000 { format!("thing {t:x} flags {:02x} {:02x} model {:x}", get::<u8>(t + 0x50), get::<u8>(t + 0x99), get::<usize>(t + 0x60)) } else { "nothing to draw".into() };
                l.push(format!("  class {c:x} {o:x}: kind {:x}, in {:x}, {:?}, {drawn}, at {:.1?}", get::<u64>(get::<usize>(o + 0x28) + 0x18), get::<usize>(o + 0x38), get::<[u8; 4]>(o + 0xe4), get::<[f32; 3]>(o + 0x190)));
            }
            // (Lights of their own, and lamps with a glare: colour and switches.)
            if c == 0x4b || c == 0x74 {
                let of: usize = get(o + 0x28);
                l.push(format!(
                    "  class {c:x} {o:x}: in {:x}, {:02x?}, {:.4?}, at {:.1?}; colour {:.3?}, by 2 to the power {:.3}, times {:.4}, on for {:.3?}; as made {:.3?}, power {:.3}, kind {}",
                    get::<usize>(o + 0x38), get::<[u8; 4]>(o + 0x324), get::<[f32; 4]>(o + 0x350), get::<[f32; 3]>(o + 0x190),
                    get::<[f32; 3]>(o + 0x310), get::<f32>(o + 0x320), get::<f32>(o + 0x334), get::<[f32; 3]>(o + 0x328),
                    get::<[f32; 3]>(of + 0xa0), get::<f32>(of + 0xd0), get::<u32>(of + 0x124)
                ));
            }
            o = get(o + 0x88);
        }
        if n > 0 {
            l.push(format!("class {c:x}: {n}"));
        }
    }
    l
}

/// What happens to a person, and from where.
fn tell(o: usize, what: &str) {
    let from = crate::report::line(&sys::fault::way(20));
    crate::say!("class {:x} {o:x} (kind {:x}) {what}, from {from}", class(o), get::<u64>(get::<usize>(o + 0x28) + 0x18));
}

for_game! {
    fn thing(t: usize, to: usize, how: i32) {
        if !NOW.load(Relaxed) {
            return own::thing()(t, to, how);
        }
        GIVEN.set(0);
        own::thing()(t, to, how);
        let (model, owner): (usize, usize) = (get(t + 0x60), get(t + 0x88));
        let place: [f32; 3] = if get::<usize>(owner + 0x288) != 0 { get(get::<usize>(owner + 0x288) + get::<i16>(t + 0x9c) as usize * 0x40 + 0x70) } else { [0.0; 3] };
        let line = format!(
            "class {:3x} owner {owner:x} thing {t:x} view {:x} mask {:x} how {how}: flags {:02x} {:02x} {:02x}, model {model:x} mask {:x} shapes {}, at {place:.1?}, box {:.1?}: gave {}",
            class(owner), get::<usize>(to) & 0xFFFFF, get::<u32>(to + 8), get::<u8>(t + 0x50), get::<u8>(t + 0x99), get::<u8>(t + 0x9a), get::<u16>(model + 0xe0), get::<i32>(model + 8), get::<[f32; 6]>(t + 0x70), GIVEN.get()
        );
        LINES.lock().unwrap().push(line);
    }
    /// A thing is made and entered in the engine's lists.
    fn made(o: usize) {
        own::made()(o);
        if (8..0x14).contains(&class(o)) {
            tell(o, "is made");
        }
    }
    fn comes(o: usize) {
        tell(o, "comes into the world");
        own::comes()(o)
    }
    fn leaves(o: usize) {
        tell(o, "leaves the world");
        own::leaves()(o)
    }
    /// The physics world says that a body has left it.
    fn outside(world: *const usize, event: usize) {
        // SAFETY: the physics library's world, its bodies (0x90 bytes each), the event with the body's number.
        let (w, n) = (unsafe { *world }, get::<i32>(event + 8) as usize);
        let b = get::<usize>(w + 0x20) + n * 0x90;
        let o: usize = get::<usize>(b + 0x88) & !1;
        crate::say!("body {n} has left the physics world (event {:x?}); of {o:x}, the step is {}", get::<[u32; 6]>(event), get::<f32>(host::at(0xf297a8)));
        (0..9).for_each(|i| crate::say!("    +{:02x} {:12.5?}  {:08x?}", i * 16, get::<[f32; 4]>(b + i * 16), get::<[u32; 4]>(b + i * 16)));
        own::outside()(world, event)
    }
}
ours! {
    outside (also): 0x435b90, fn(*const usize, usize), outside;
    made (also): 0x2deae0, fn(usize), made;
    comes (also): 0x5ab970, fn(usize), comes;
    leaves (also): 0x5abd50, fn(usize), leaves;
    thing (also): 0x230320, fn(usize, usize, i32), thing;
}

//! A small JavaScript engine of our own, for local pages that draw themselves with scripts.
//! Nothing in it can open files, reach the network or start programs: those functions do not exist.
//! What it supports and its limits: docs/Script Engine.md.

mod builtins;
pub mod dom;
pub mod interp;
pub mod page;
mod parse;
mod regex;
mod web;
#[cfg(test)]
mod tests;

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

/// Stack of a page's thread. Limits::stack leaves room above it for the built in work.
pub const STACK: usize = 8 << 20;

/// The system allocator, counting bytes per thread. A page runs on its own thread, so this is
/// how its memory limit is measured without asking the system.
struct Counting;

thread_local! {
    static LIVE: Cell<isize> = const { Cell::new(0) };
}

fn count(n: isize) {
    let _ = LIVE.try_with(|c| c.set(c.get() + n));
}

/// Bytes this thread has asked for and not given back.
pub fn live_bytes() -> isize {
    LIVE.try_with(Cell::get).unwrap_or(0)
}

// SAFETY: every call goes to System unchanged; the counter never allocates.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        count(l.size() as isize);
        unsafe { System.alloc(l) }
    }
    unsafe fn alloc_zeroed(&self, l: Layout) -> *mut u8 {
        count(l.size() as isize);
        unsafe { System.alloc_zeroed(l) }
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        count(-(l.size() as isize));
        unsafe { System.dealloc(p, l) }
    }
    unsafe fn realloc(&self, p: *mut u8, l: Layout, n: usize) -> *mut u8 {
        count(n as isize - l.size() as isize);
        unsafe { System.realloc(p, l, n) }
    }
}

#[global_allocator]
static ALLOC: Counting = Counting;

/// A number the way JavaScript prints it.
pub fn num_str(n: f64) -> String {
    if n.is_nan() {
        return "NaN".into();
    }
    if n.is_infinite() {
        return if n > 0.0 { "Infinity" } else { "-Infinity" }.into();
    }
    if n == 0.0 {
        return "0".into();
    }
    if n.abs() >= 1e21 || n.abs() < 1e-6 {
        let s = format!("{n:e}");
        return match s.split_once('e') {
            Some((m, e)) if !e.starts_with('-') => format!("{m}e+{e}"),
            _ => s,
        };
    }
    n.to_string()
}

/// Text to number the way JavaScript reads it: blank is 0, anything odd is NaN.
pub fn str_num(s: &str) -> f64 {
    let s = s.trim();
    if s.is_empty() {
        return 0.0;
    }
    if let Some((r, d)) = s.get(..2).and_then(|p| match &*p.to_ascii_lowercase() {
        "0x" => Some((16, &s[2..])),
        "0o" => Some((8, &s[2..])),
        "0b" => Some((2, &s[2..])),
        _ => None,
    }) {
        if d.is_empty() || !d.chars().all(|c| c.is_digit(r)) {
            return f64::NAN;
        }
        return d.chars().fold(0.0, |n, c| n * r as f64 + c.to_digit(r).unwrap_or(0) as f64);
    }
    match s.trim_start_matches(['+', '-']) {
        "Infinity" => return if s.starts_with('-') { f64::NEG_INFINITY } else { f64::INFINITY },
        // Rust also reads "inf" and "nan", JavaScript does not
        t if !t.starts_with(|c: char| c.is_ascii_digit() || c == '.') => return f64::NAN,
        _ => {}
    }
    s.parse().unwrap_or(f64::NAN)
}

pub fn pow(x: f64, y: f64) -> f64 {
    if y.is_nan() || (x.abs() == 1.0 && y.is_infinite()) { f64::NAN } else { x.powf(y) }
}

#[cfg(test)]
mod number_tests {
    use super::*;

    #[test]
    fn numbers_print_and_read_like_javascript() {
        for (n, s) in [(0.1 + 0.2, "0.30000000000000004"), (-0.0, "0"), (1e21, "1e+21"), (123456789012345680000.0, "123456789012345680000"), (1e-7, "1e-7"), (1.5e-9, "1.5e-9"), (0.000001, "0.000001"), (-12.5, "-12.5"), (f64::NAN, "NaN")] {
            assert_eq!(num_str(n), s);
        }
        assert_eq!(str_num(" 12.5 "), 12.5);
        assert_eq!(str_num(""), 0.0);
        assert_eq!(str_num("0x1F"), 31.0);
        assert_eq!(str_num("-Infinity"), f64::NEG_INFINITY);
        for s in ["inf", "nan", "12px", "0x", "--1", "1 2"] {
            assert!(str_num(s).is_nan(), "{s}");
        }
    }

    #[test]
    fn the_counter_follows_what_this_thread_holds() {
        let before = live_bytes();
        let v = vec![0u8; 100_000];
        assert!(live_bytes() - before >= 100_000);
        drop(v);
        assert!(live_bytes() - before < 1000);
    }
}

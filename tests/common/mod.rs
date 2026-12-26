//! Test-only W^X buffer. The mapping follows the exact code length so spill
//! and long-branch stress tests need no fixed page-size assumption.
use std::ffi::c_void;
unsafe extern "C" {
    fn mmap(
        addr: *mut c_void,
        len: usize,
        prot: i32,
        flags: i32,
        fd: i32,
        offset: i64,
    ) -> *mut c_void;
    fn mprotect(addr: *mut c_void, len: usize, prot: i32) -> i32;
    fn munmap(addr: *mut c_void, len: usize) -> i32;
}
pub struct Native(pub *mut c_void, usize);
impl Native {
    pub fn new(code: &[u8]) -> Self {
        unsafe {
            let mem = mmap(std::ptr::null_mut(), code.len(), 3, 0x22, -1, 0);
            assert_ne!(mem as isize, -1);
            let buf = Self(mem, code.len());
            std::ptr::copy_nonoverlapping(code.as_ptr(), mem.cast::<u8>(), code.len());
            assert_eq!(mprotect(mem, code.len(), 5), 0);
            buf
        }
    }
}
impl Drop for Native {
    fn drop(&mut self) {
        unsafe { assert_eq!(munmap(self.0, self.1), 0) }
    }
}

// SPDX-License-Identifier: GPL-2.0

//! Scoped access to a proc handler's kernel buffer, cursors and stock parsers.

use super::bindings;
use crate::ffi::c_void;
use core::{
    mem::{
        size_of,
        size_of_val, //
    },
    ptr::{
        from_mut,
        null,
        null_mut, //
    }, //
};
use kernel::{
    error::to_result,
    prelude::*, //
};

/// Stock parser compatible with an entry's permanent backing storage.
#[derive(Clone, Copy)]
pub enum Parser {
    /// Signed integers without bounds.
    Int,
    /// Signed integers with optional bounds.
    IntMinMax,
    /// Unsigned integer with optional bounds.
    UintMinMax,
    /// Unsigned longs with optional bounds.
    UlongMinMax,
    /// NUL-terminated byte string.
    String,
}

/// One proc handler invocation. The proc core handles user copies; this is its kernel buffer.
pub struct Request<'a> {
    table: &'a bindings::ctl_table,
    parser: Option<Parser>,
    write: i32,
    buffer: *mut c_void,
    len: &'a mut usize,
    pos: &'a mut i64,
    capacity: usize,
}

impl<'a> Request<'a> {
    /// Borrows raw `proc_handler` arguments for the duration of the callback.
    ///
    /// # Safety
    /// The table must be initialized and immutable for `'a`. Buffer and cursors must satisfy
    /// the `proc_handler` contract, including exclusive access for `'a`. When specified, the
    /// parser must accept the entry's backing storage, byte length and bounds in this direction.
    #[inline(always)]
    pub unsafe fn from_raw(
        table: *const bindings::ctl_table,
        write: i32,
        buffer: *mut c_void,
        len: *mut usize,
        pos: *mut i64,
        parser: Option<Parser>,
    ) -> Self {
        // SAFETY: The caller supplies the shared table and exclusive cursors for this call.
        let (table, len, pos) = unsafe { (&*table, &mut *len, &mut *pos) };
        Self {
            table,
            parser,
            write,
            buffer,
            capacity: *len,
            len,
            pos,
        }
    }

    /// Whether the caller is writing a value.
    #[inline(always)]
    pub fn is_write(&self) -> bool {
        self.write != 0
    }

    /// The backing address or opaque selector stored in the entry.
    #[inline(always)]
    pub fn data(&self) -> *mut c_void {
        self.table.data
    }

    /// Current length as updated by the last parser or output operation.
    #[inline(always)]
    pub fn len(&self) -> usize {
        *self.len
    }

    /// Whether the current length is zero.
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Current file position in bytes.
    #[inline(always)]
    pub fn position(&self) -> i64 {
        *self.pos
    }

    /// Copies staged write input without advancing either cursor.
    #[inline(always)]
    pub fn copy_input(&self, dest: &mut [u8]) -> Result<usize> {
        if !self.is_write() {
            return Err(EINVAL);
        }
        let count = dest.len().min(self.len()).min(self.capacity);
        if count != 0 {
            // SAFETY: The write buffer is initialized up to capacity and exclusively borrowed.
            unsafe { core::ptr::copy_nonoverlapping(self.buffer.cast(), dest.as_mut_ptr(), count) };
        }
        Ok(count)
    }

    /// Copies staged read output and publishes the transferred length and updated position.
    #[inline(always)]
    pub fn copy_output(&mut self, source: &[u8]) -> Result<usize> {
        if self.is_write() {
            return Err(EINVAL);
        }
        let count = source.len().min(self.len()).min(self.capacity);
        if count != 0 {
            // SAFETY: The exclusive read buffer has room for count bytes.
            unsafe { core::ptr::copy_nonoverlapping(source.as_ptr(), self.buffer.cast(), count) };
        }
        *self.len = count;
        *self.pos = self.pos.wrapping_add(count as i64);
        Ok(count)
    }

    /// Runs the entry's parser on a copy of its descriptor, retaining the kernel's cursors.
    #[inline(always)]
    pub fn parse(&mut self) -> Result {
        self.parse_capped(usize::MAX)
    }

    /// Runs the same parser with the descriptor's storage capped at `max_bytes`.
    #[inline(always)]
    pub fn parse_capped(&mut self, max_bytes: usize) -> Result {
        let parser = self.parser.ok_or(EINVAL)?;
        self.parse_entry(parser, max_bytes)
    }

    /// Reads a signed integer entry without applying its write bounds.
    #[inline(always)]
    pub fn read_ints_capped(&mut self, max_bytes: usize) -> Result {
        if self.is_write() || !matches!(self.parser, Some(Parser::Int | Parser::IntMinMax)) {
            return Err(EINVAL);
        }
        self.parse_entry(Parser::Int, max_bytes)
    }

    #[inline(always)]
    fn parse_entry(&mut self, parser: Parser, max_bytes: usize) -> Result {
        let mut table = *self.table;
        table.maxlen = (table.maxlen as usize).min(max_bytes) as i32;
        // SAFETY: Callers select a parser compatible with the entry's storage and bounds.
        unsafe { self.run(parser, &table) }
    }

    /// Runs `proc_dointvec` on caller-owned signed integers, using no entry bounds.
    #[inline(always)]
    pub fn ints(&mut self, values: &mut [i32]) -> Result {
        // SAFETY: The slice supplies initialized, exclusive signed integer storage.
        unsafe { self.scratch(Parser::Int, values.as_mut_ptr().cast(), size_of_val(values)) }
    }

    /// Runs `proc_dointvec_minmax` on a caller-owned integer with no entry bounds.
    #[inline(always)]
    pub fn int_minmax(&mut self, value: &mut i32) -> Result {
        // SAFETY: The scalar supplies exclusive storage of the correct size and type.
        unsafe { self.scratch(Parser::IntMinMax, from_mut(value).cast(), size_of::<i32>()) }
    }

    /// Runs `proc_doulongvec_minmax` on one caller-owned unsigned long, without bounds.
    #[inline(always)]
    pub fn ulong(&mut self, value: &mut usize) -> Result {
        // SAFETY: usize matches the kernel's unsigned long size and alignment.
        unsafe {
            self.scratch(
                Parser::UlongMinMax,
                from_mut(value).cast(),
                size_of::<usize>(),
            )
        }
    }

    /// Runs `proc_dostring` on a caller-owned, NUL-terminated byte buffer.
    ///
    /// The buffer must hold a NUL on writes too: with strict sysctl writes the kernel takes
    /// `strlen()` of the current contents before it applies the length limit.
    #[inline(always)]
    pub fn string(&mut self, text: &mut [u8]) -> Result {
        if !text.contains(&0) {
            return Err(EINVAL);
        }
        // SAFETY: The slice is writable for its length and holds a NUL, so the parser's
        // strlen() stays inside it.
        unsafe { self.scratch(Parser::String, text.as_mut_ptr().cast(), text.len()) }
    }

    #[inline(always)]
    unsafe fn scratch(&mut self, parser: Parser, data: *mut c_void, size: usize) -> Result {
        let table = bindings::ctl_table {
            procname: null(),
            data,
            maxlen: i32::try_from(size).map_err(|_| EINVAL)?,
            mode: self.table.mode,
            proc_handler: None,
            poll: null_mut(),
            extra1: null_mut(),
            extra2: null_mut(),
        };
        // SAFETY: The caller supplies the scratch storage required by the parser.
        unsafe { self.run(parser, &table) }
    }

    #[inline(always)]
    unsafe fn run(&mut self, parser: Parser, table: &bindings::ctl_table) -> Result {
        // SAFETY: Each parser receives its required descriptor, staging buffer and cursors.
        to_result(unsafe {
            match parser {
                Parser::Int => {
                    bindings::proc_dointvec(table, self.write, self.buffer, self.len, self.pos)
                }
                Parser::IntMinMax => bindings::proc_dointvec_minmax(
                    table,
                    self.write,
                    self.buffer,
                    self.len,
                    self.pos,
                ),
                Parser::UintMinMax => bindings::proc_douintvec_minmax(
                    table,
                    self.write,
                    self.buffer,
                    self.len,
                    self.pos,
                ),
                Parser::UlongMinMax => bindings::proc_doulongvec_minmax(
                    table,
                    self.write,
                    self.buffer,
                    self.len,
                    self.pos,
                ),
                Parser::String => {
                    bindings::proc_dostring(table, self.write, self.buffer, self.len, self.pos)
                }
            }
        })
    }
}

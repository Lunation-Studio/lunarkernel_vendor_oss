// SPDX-License-Identifier: GPL-2.0

//! A read-only walk of a C intrusive list (`struct list_head`), as `list_for_each_entry()`.

use crate::bindings;
use core::marker::PhantomData;

/// The entries of a C list in order, front to back, or back to front with `rev()`
/// (`list_for_each_entry_reverse()`).
///
/// Each entry is a `T` (a transparent wrapper of the C container type) whose link lies `offset`
/// bytes into it, as `container_of()` computes it.
pub(crate) struct Iter<'a, T> {
    front: *const bindings::list_head,
    back: *const bindings::list_head,
    offset: usize,
    done: bool,
    _entries: PhantomData<&'a T>,
}

impl<'a, T> Iter<'a, T> {
    /// Walks the list at `head`.
    ///
    /// # Safety
    /// `head` is an initialized list head, and every other node of the list is the link at
    /// `offset` inside a `T`. The list does not change and its entries stay allocated for `'a`
    /// (normally the borrow of the lock that protects the list).
    #[inline]
    pub(crate) unsafe fn new(head: *const bindings::list_head, offset: usize) -> Self {
        // SAFETY: the caller passes an initialized head that does not change for 'a.
        let (front, back) = unsafe { ((*head).next.cast_const(), (*head).prev.cast_const()) };
        Self {
            front,
            back,
            offset,
            done: front == head,
            _entries: PhantomData,
        }
    }

    #[inline]
    fn entry(&self, node: *const bindings::list_head) -> &'a T {
        // SAFETY: by the contract of new, a node other than the head is the link at offset
        // inside a T that stays allocated and unchanged for 'a.
        unsafe { &*node.byte_sub(self.offset).cast::<T>() }
    }
}

impl<'a, T> Iterator for Iter<'a, T> {
    type Item = &'a T;

    #[inline]
    fn next(&mut self) -> Option<&'a T> {
        if self.done {
            return None;
        }
        let node = self.front;
        if node == self.back {
            self.done = true;
        } else {
            // SAFETY: node is a live link of the unchanged list (contract of new).
            self.front = unsafe { (*node).next.cast_const() };
        }
        Some(self.entry(node))
    }
}

impl<'a, T> DoubleEndedIterator for Iter<'a, T> {
    #[inline]
    fn next_back(&mut self) -> Option<&'a T> {
        if self.done {
            return None;
        }
        let node = self.back;
        if node == self.front {
            self.done = true;
        } else {
            // SAFETY: node is a live link of the unchanged list (contract of new).
            self.back = unsafe { (*node).prev.cast_const() };
        }
        Some(self.entry(node))
    }
}

impl<T> core::iter::FusedIterator for Iter<'_, T> {}

// SPDX-License-Identifier: GPL-2.0
//! Counted OF nodes and owned property strings.
use crate::bindings;
use core::ffi::CStr;

/// A counted device-tree node, released with of_node_put.
pub struct Node(core::ptr::NonNull<bindings::device_node>);

// SAFETY: OF references and read-only lookups can run on any process-context task.
unsafe impl Send for Node {}

// SAFETY: tree property operations serialize their own access and return owned copies.
unsafe impl Sync for Node {}

impl Node {
    /// Finds the first node with the given exact name, taking a reference.
    pub fn by_name(name: &CStr) -> Option<Self> {
        // SAFETY: name is terminated; C returns a counted node or NULL.
        core::ptr::NonNull::new(unsafe { bindings::node_find(name.as_ptr().cast()) }).map(Self)
    }

    /// A raw node address for subsystem-specific FFI, valid only while self is retained.
    pub fn as_ptr(&self) -> *mut bindings::device_node {
        self.0.as_ptr()
    }

    /// Makes an owned copy of a string property, including the first terminating NUL.
    pub fn string(&self, name: &CStr) -> crate::error::Result<OwnedString> {
        // SAFETY: both node and name are live; C copies the property to a private allocation.
        let raw = kernel::error::from_err_ptr(unsafe {
            bindings::node_string(self.0.as_ptr(), name.as_ptr().cast())
        })?;
        Ok(OwnedString(
            core::ptr::NonNull::new(raw).ok_or(kernel::error::code::ENOMEM)?,
        ))
    }

    /// Counts the panel phandles, retaining the kernel's negative error result.
    pub fn panel_count(&self) -> i32 {
        // SAFETY: the node reference protects the property during this read.
        unsafe { bindings::node_panel_count(self.0.as_ptr()) }
    }
}

impl Drop for Node {
    fn drop(&mut self) {
        // SAFETY: balances exactly the reference obtained from by_name.
        unsafe { bindings::node_put(self.0.as_ptr()) };
    }
}

/// A private, immutable, kernel-allocated terminated string.
pub struct OwnedString(core::ptr::NonNull<crate::ffi::c_char>);

// SAFETY: ownership may move between tasks and kfree is process-context independent.
unsafe impl Send for OwnedString {}

// SAFETY: immutable content remains allocated through every shared borrow.
unsafe impl Sync for OwnedString {}

impl core::ops::Deref for OwnedString {
    type Target = CStr;

    fn deref(&self) -> &CStr {
        // SAFETY: node_string returned a private terminated allocation, freed only after self.
        unsafe { CStr::from_ptr(self.0.as_ptr().cast()) }
    }
}

impl Drop for OwnedString {
    fn drop(&mut self) {
        // SAFETY: this is the sole owner of the helper's allocated string.
        unsafe { bindings::string_free(self.0.as_ptr()) };
    }
}

/// The OF node borrowed during a device-core callback.
#[cfg(CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO)]
pub struct DeviceNode<'a>(
    core::ptr::NonNull<bindings::device_node>,
    core::marker::PhantomData<&'a crate::device::Device<crate::device::Core>>,
);

#[cfg(CONFIG_LUNAR_RUST_LUNAR_DEVICE_IO)]
impl<'a> DeviceNode<'a> {
    /// Borrows the node attached to the device, if the bus supplied one.
    pub fn of_device(dev: &'a crate::device::Device<crate::device::Core>) -> Option<Self> {
        // SAFETY: during the device-core callback the bus retains the device and its OF node.
        let node = unsafe { (*crate::compat::device_raw(dev)).of_node };
        core::ptr::NonNull::new(node).map(|node| Self(node, core::marker::PhantomData))
    }

    /// The borrowed node address for an immediate OF lookup.
    pub(crate) fn as_ptr(&self) -> *mut bindings::device_node {
        self.0.as_ptr()
    }

    /// Reads the first cell of a u32 property, preserving the native OF error.
    pub fn u32(&self, property: &CStr) -> crate::error::Result<u32> {
        let mut value = 0;
        // SAFETY: the node and name are live, and the output has room for exactly one cell.
        kernel::error::to_result(unsafe {
            bindings::of_property_read_variable_u32_array(
                self.as_ptr(),
                property.as_ptr().cast(),
                &mut value,
                1,
                0,
            )
        })?;
        Ok(value)
    }
}

// Keep new impl blocks after the original impls: their order participates in Rust export names.
impl Node {
    /// Iterates over every node of the tree (C `of_find_all_nodes`), each with its own reference.
    ///
    /// The iterator holds a reference on its position, which it drops when it ends or is dropped,
    /// also after a `break`. Process context.
    pub fn all() -> impl Iterator<Item = Node> {
        AllNodes {
            at: core::ptr::null_mut(),
            done: false,
        }
    }

    /// Whether the node has the property `name`, with or without a value (C
    /// `of_property_present`).
    pub fn property_present(&self, name: &CStr) -> bool {
        // SAFETY: the node reference and name are live; the lookup takes the tree lock and
        // returns a property pointer that is only compared with NULL.
        !unsafe {
            bindings::of_find_property(self.0.as_ptr(), name.as_ptr().cast(), core::ptr::null_mut())
        }
        .is_null()
    }

    /// Whether the node's `compatible` property lists `compatible` (C
    /// `of_device_is_compatible`).
    pub fn is_compatible(&self, compatible: &CStr) -> bool {
        // SAFETY: the node reference and string are live; the lookup takes the tree lock.
        unsafe {
            bindings::of_device_is_compatible(self.0.as_ptr(), compatible.as_ptr().cast()) != 0
        }
    }
}

/// The position of [`Node::all`], holding one reference unless it is NULL.
///
/// `done` keeps the iterator fused: after the last node the position is NULL again, which
/// `of_find_all_nodes` would read as the start of the tree.
struct AllNodes {
    at: *mut bindings::device_node,
    done: bool,
}

impl Iterator for AllNodes {
    type Item = Node;

    fn next(&mut self) -> Option<Node> {
        if self.done {
            return None;
        }
        // SAFETY: of_find_all_nodes drops the reference that the position holds (none for NULL)
        // and returns the next node with a new one, which the position keeps; node_get takes
        // the extra reference that the returned Node owns.
        let node = unsafe {
            self.at = bindings::of_find_all_nodes(self.at);
            if self.at.is_null() {
                self.done = true;
                return None;
            }
            bindings::node_get(self.at)
        };
        core::ptr::NonNull::new(node).map(Node)
    }
}

impl core::iter::FusedIterator for AllNodes {}

impl Drop for AllNodes {
    fn drop(&mut self) {
        // SAFETY: balances the reference that the position holds; of_node_put accepts NULL.
        unsafe { bindings::node_put(self.at) };
    }
}

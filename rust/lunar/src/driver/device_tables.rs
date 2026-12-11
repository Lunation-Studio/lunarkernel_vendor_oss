// SPDX-License-Identifier: GPL-2.0

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __device_tables {
    ($bus:literal, $id:path;
     $({ attrs: [$($attrs:tt)*], vis: [$vis:vis,], name: $name:ident,
         module_table: $module:ident, info: ($info:ty), entries: ($data:expr), },)*) => {
        $($crate::__device_tables!(@table $bus, $id, [$($attrs)*] [$vis,] $name $module ($info) ($data));)*
    };
    (@table $bus:literal, $id:path, [$($attrs:tt)*] [$vis:vis,] $name:ident
       $module:ident ($info:ty) ($data:expr)) => {
        $($attrs)*
        /// Device IDs and their associated driver information.
        $vis const $name: $crate::device_id::IdArray<$id, $info, { $data.len() }> =
            $crate::device_id::IdArray::new($data);
        $($attrs)*
        $crate::module_device_table!($bus, $module, $name);
    };
}

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __of_device_table {
    ($($tokens:tt)*) => { $crate::__device_tables!("of", $crate::of::DeviceId; $($tokens)*); };
}

#[doc(hidden)]
#[macro_export]
#[allow_internal_unsafe]
macro_rules! __i2c_device_table {
    ($($tokens:tt)*) => { $crate::__device_tables!("i2c", $crate::i2c::DeviceId; $($tokens)*); };
}

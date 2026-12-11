// SPDX-License-Identifier: GPL-2.0

use super::*;

/// The sites the scan finds in the files `files` (path, text), in order, with the fields that
/// cannot stand in the golden left out as lunar leaves them out.
fn sites(files: &[(&str, &str)]) -> Vec<AbiSite> {
    let sources: Vec<Source> = files
        .iter()
        .map(|(path, text)| Source {
            path: (*path).to_string(),
            text: (*text).to_string(),
        })
        .collect();
    abi(&sources)
        .files
        .into_iter()
        .flat_map(|file| file.nodes)
        .filter(|site| valid_field(&site.node.path) && valid_field(&site.node.mode))
        .collect()
}

/// The rows the scan finds in the files `files` (path, text), sorted and deduplicated, with
/// the fields that cannot stand in the golden left out as lunar leaves them out.
fn rows(files: &[(&str, &str)]) -> Vec<String> {
    let nodes: BTreeSet<Node> = sites(files).into_iter().map(|site| site.node).collect();
    nodes.iter().map(Node::row).collect()
}

/// Whether `text` can stand in a field of the golden.
fn valid_field(text: &str) -> bool {
    !text.is_empty() && !text.chars().any(|c| c.is_whitespace() || c.is_control())
}

#[test]
fn rust_wrappers_give_names_modes_and_parents() {
    let main = r#"
use lunar::procfs::{Dir, Root};
use lunar::sysctl::Table;
lunar::sysctl! {
    TABLE {
        path: (c"core", c"x"),
        knob: u32 { default: 0, min: zero, max: int_max },
        other: u32 { data: ffi::VALUE, min: zero, max: &MAX, perm: root_only, handler: Apply },
    },
}
lunar::miscdevice! {
    NODE { name: node, ioctl: node_ioctl },
    OTHER { name: c"moded", perm: group_rw, ioctl: other_ioctl },
}
lunar::sysfs! {
    Attrs {
        show: show, store: store,
        alpha { index: 0, perm: group_read },
        beta { index: 1, perm: 0o664, store: none },
    },
}
lunar::elevator_attrs! {
    ATTRS: X {
        symbol: x_attrs,
        read_expire { index: 0 },
        write_expire { index: 1 },
    },
}
static FAMILY: genl::Family = genl::Family::new(Config {
    name: c"fam",
    version: 3,
    policy: &[],
});
fn init() -> Result {
    let mut dir = Dir::new(c"top")?;
    dir.add_file(c"file", Perm::READ_ONLY, &DATA)?;
    let mut sub = dir.add_dir(c"sub")?;
    sub.add_file(c"deep", Perm::octal(0o600), &DATA)?;
    let proc = match Dir::new(c"matched") {
        Ok(mut found) => {
            found.add_file(c"inside", lunar::Perm::DEFAULT, &DATA)?;
            found
        }
        Err(e) => return Err(e),
    };
    let mut root = Root::new();
    root.add_file(c"at_root", Perm::ROOT_READ, &DATA)?;
    self.field.add_file(c"unknown_parent", Perm::READ_ONLY, &DATA)?;
    let _ = ELSEWHERE.register(c"walt");
    let _ = NOT_A_TABLE.register(c"ignored");
    let k = KObj::new(c"kobj", Parent::Kernel)?;
    let _ = KObj::new(c"child", Parent::Kobj(&k))?;
    let _ = KObj::new(&name, Parent::Mm)?;
    let counters = stats::Dir::get(c"core", c"x")?;
    let _ = stats::File::add(&counters, &NAMES, &COUNTERS)?;
    Ok(())
}
"#;
    let other = r#"
pub(crate) static ELSEWHERE: Table<1> = Table::new([entry!("hidden", 0o644)]);
pub(crate) const START: u32 = 0x0000_f000;
pub(crate) const COMPUTED: u32 = ioc(1, 2, 4);
pub(crate) const UNKNOWN: u32 = ioc(1, 3, 4);
const _: () = assert!(COMPUTED == 0x4004_0002);
fn ioctl(cmd: u32) -> Result {
    match cmd {
        policy::START => {}
        COMPUTED | UNKNOWN => {}
        0x10 if ready() => {}
        0x20..=0x22 => {}
        0 => {}
        _ => return Err(EINVAL),
    }
    Ok(())
}
fn not_a_handler(cmd: u32) {
    match cmd {
        0x99 => {}
        _ => {}
    }
}
"#;
    let debug = r#"
use lunar::debugfs::ResidentDir;
fn register() {
    let directory = ResidentDir::new(c"walt", None);
    let nested = ResidentDir::new(c"nested", Some(&directory));
    directory.create_u32(c"features", Perm::DEFAULT, ptr);
    nested.read_only::<Counters>(c"counters", Perm::READ_ONLY);
}
"#;
    assert_eq!(
        rows(&[("main.rs", main), ("other.rs", other), ("debug.rs", debug)]),
        [
            "debugfs\twalt/\t-",
            "debugfs\twalt/features\t0644",
            "debugfs\twalt/nested/\t-",
            "debugfs\twalt/nested/counters\t0444",
            "dev\tmoded\t0660",
            "dev\tnode\t-",
            "genl\tfam\tv3",
            "ioctl\t-\t0x10",
            "ioctl\t-\t0x20",
            "ioctl\t-\t0x21",
            "ioctl\t-\t0x22",
            "ioctl\tCOMPUTED\t0x40040002",
            "ioctl\tSTART\t0xf000",
            "ioctl\tUNKNOWN\t?",
            "proc\t?/unknown_parent\t0444",
            "proc\tat_root\t0400",
            "proc\tmatched/\t-",
            "proc\tmatched/inside\t0644",
            "proc\ttop/\t-",
            "proc\ttop/file\t0444",
            "proc\ttop/sub/\t-",
            "proc\ttop/sub/deep\t0600",
            "sysctl\tlunar/core/x/knob\t0644",
            "sysctl\tlunar/core/x/other\t0600",
            "sysctl\twalt/\t-",
            "sysfs\t?/alpha\t0640",
            "sysfs\t?/beta\t0664",
            "sysfs\tblock/*/queue/iosched/read_expire\t0644",
            "sysfs\tblock/*/queue/iosched/write_expire\t0644",
            "sysfs\tkernel/kobj/\t-",
            "sysfs\tkernel/kobj/child/\t-",
            "sysfs\tkernel/lunar/core/x/stats\t-",
        ]
    );
}

#[test]
fn declaration_blocks_resolve_dirs_and_modes_in_source_order() {
    let rust = r#"
lunar::sysfs! {
    #[cfg(CONFIG_TEST)]
    pub(crate) Attrs: State<Foo, Bar> {
        #[cfg(CONFIG_TEST)]
        value { index: Row::Value, perm: 0o6_64 },
        status { show: State::show },
        dir: c"controls",
    },
    Other { setting { perm: group_read } },
}
lunar::sysctl! {
    LIMITS {
        limit: u32 { max: 4, min: one, default: 2, perm: root_write },
        name: [u8; 8] { default: *b"lunar\0\0\0" },
        path: "kernel/demo",
    },
}
lunar::proc! {
    NODES { stats { file: Stats, data: &STATS, perm: root_read }, dir: demo },
    ROOT { proc_status: Status<Foo, Bar> },
}
lunar::debugfs! {
    NODES { short: Stats, counters { perm: read_only, file: Counters }, dir: c"debug" },
    ROOT { snapshot: Snapshot },
}
lunar::elevator_attrs! { SCHED: Ops { expired { index: 0, perm: root_only } } }
lunar::cgroup! {
    FILES {
        controller: memory,
        prefix: mctrl,
        score { read_u64: score_read },
        #[cfg(CONFIG_TEST)]
        group_param { root_only: true, show: param_show },
    },
    BARE { controller: memory, reclaim { write: reclaim_write } },
}
lunar::cgroup! {
    PREFER {
        controller: cpu,
        cfs_prefer_order {
            read_s64: cfs_prefer_order_read,
            write_s64: cfs_prefer_order_write,
        },
    },
}
"#;
    assert_eq!(
        sites(&[("main.rs", rust)])
            .into_iter()
            .map(|site| site.node.row())
            .collect::<Vec<_>>(),
        [
            "sysfs\t?/controls/value\t0664",
            "sysfs\t?/controls/status\t0644",
            "sysfs\t?/setting\t0640",
            "sysctl\tkernel/demo/limit\t0200",
            "sysctl\tkernel/demo/name\t0644",
            "proc\tdemo/\t-",
            "proc\tdemo/stats\t0400",
            "proc\tproc_status\t0644",
            "debugfs\tdebug/\t-",
            "debugfs\tdebug/short\t0644",
            "debugfs\tdebug/counters\t0444",
            "debugfs\tsnapshot\t0644",
            "sysfs\tblock/*/queue/iosched/expired\t0600",
            "cgroup\tmctrl.score\t-",
            "cgroup\tmctrl.group_param\t-",
            "cgroup\treclaim\t-",
            "cgroup\tcfs_prefer_order\t-",
        ]
    );
}

#[test]
fn raw_sysctl_table_and_low_level_perm_preserve_modes() {
    let rust = r#"
use lunar::procfs::Root;
static RAW: Table<1> = Table::new([
    Entry::from_raw(bindings::ctl_table { mode: 0o664, procname: c"tuning".as_ptr().cast(), ..BASE }),
]);
fn init() {
    RAW.register(c"walt");
    let mut root = Root::new();
    root.add_file_at_path(c"a/b", lunar::Perm::octal(0o3146u16), &STATE);
}
"#;
    assert_eq!(
        rows(&[("main.rs", rust)]),
        ["proc\ta/b\t03146", "sysctl\twalt/tuning\t0664"]
    );
}

#[test]
fn parents_resolve_only_within_the_function_of_the_call() {
    // Rust: a binding of another function, and a variable assigned again.
    let rust = r#"
use lunar::procfs::Dir;
fn one() -> Result {
    let mut d = Dir::new(c"one")?;
    d.add_file(c"x", Perm::READ_ONLY, &DATA)?;
    Ok(())
}
fn two(d: &mut Dir) -> Result {
    d.add_file(c"y", Perm::READ_ONLY, &DATA)?;
    Ok(())
}
fn three() -> Result {
    let mut e = Dir::new(c"three")?;
    e = Dir::new(c"four")?;
    e.add_file(c"z", Perm::READ_ONLY, &DATA)?;
    Ok(())
}
fn six() -> Result {
    let mut d = Dir::new(c"six")?;
    d.add_file(c"u", Perm::READ_ONLY, &DATA)?;
    Ok(())
}
fn five() -> Result {
    let f = match Dir::new(c"five") {
        Ok(mut g) => g,
        Err(e) => return Err(e),
    };
    f.add_file(c"v", Perm::READ_ONLY, &DATA)?;
    Ok(())
}
"#;
    assert_eq!(
        rows(&[("main.rs", rust)]),
        [
            "proc\t?/y\t0444",
            "proc\t?/z\t0444",
            "proc\tfive/\t-",
            "proc\tfive/v\t0444",
            "proc\tfour/\t-",
            "proc\tone/\t-",
            "proc\tone/x\t0444",
            "proc\tsix/\t-",
            "proc\tsix/u\t0444",
            "proc\tthree/\t-",
        ]
    );
}

#[test]
fn rust_ioctl_handlers_with_a_base_or_a_dispatch_function() {
    let lb = r#"
fn ioctl(command: u32, arg: UserPtr) -> Result {
    let nr = command.wrapping_sub(0xc108_4c00);
    match nr {
        7 if ffi::only_collect() => return Ok(()),
        8 => return info(arg),
        1 | 2 | 7 | 0x10 => (),
        _ => return Err(EPERM),
    }
    let len = if nr == 7 { 16 } else { 8 };
    match nr {
        1 => start(len),
        0x11 | 0x13 => hot(),
        _ => Err(EPERM),
    }
}
"#;
    assert_eq!(
        rows(&[("main.rs", lb)]),
        [
            "ioctl\t-\t0xc1084c01",
            "ioctl\t-\t0xc1084c02",
            "ioctl\t-\t0xc1084c07",
            "ioctl\t-\t0xc1084c08",
            "ioctl\t-\t0xc1084c10",
            "ioctl\t-\t0xc1084c11",
            "ioctl\t-\t0xc1084c13",
        ]
    );
    let userd = r#"
const HELLO: u32 = ioc(IOC_READ | IOC_WRITE, 0x01, size_of::<Hello>());
const SET: u32 = 0x4004_5910;
const _: () = assert!(HELLO == 0xc018_5901);
impl Ioctl for Device {
    fn ioctl(&self, cmd: u32, arg: UserArg) -> c_long {
        match command(cmd, arg) {
            Ok(()) => 0,
            Err(error) => error.to_errno() as c_long,
        }
    }
}
fn command(cmd: u32, arg: UserArg) -> Result {
    match cmd {
        HELLO => hello(arg),
        SET if !ready() => Err(EPROTO),
        SET => set(arg),
        _ => Err(ENOTTY),
    }
}
fn unrelated(cmd: u32) {
    match cmd {
        0x99 => {}
        _ => {}
    }
}
"#;
    assert_eq!(
        rows(&[("main.rs", userd)]),
        ["ioctl\tHELLO\t0xc0185901", "ioctl\tSET\t0x40045910"]
    );
    assert!(rust_ioctl_handler(&blank_comments(userd)).is_some());
    assert_eq!(
        rust_ioctl_handler(&blank_comments(
            "// fn ioctl(cmd: u32) {}\nfn unrelated(cmd: u32) {}\n"
        )),
        None
    );
    assert!(
        rust_ioctl_handler("fn perf_ioctl(cmd: u32) -> i32 { match cmd { _ => 0 } }").is_some()
    );
    assert!(rust_ioctl_handler("fn a_ioctl(cmd: u32) -> u32 { cmd.wrapping_sub(BASE) }").is_some());
    // An index or a registry dispatch, or no command parameter: no fixed numbers.
    assert_eq!(
        rust_ioctl_handler(
            "fn ioctl(cmd: u32) -> i32 { match cmd & 0xff { 1 => 0, _ => -1 } }\n\
             fn reg_ioctl(cmd: u32) -> i32 { match TABLE.call(cmd) { _ => 0 } }\n\
             fn on_set_ioctl(arg: UserArg) -> i32 { match arg { _ => 0 } }\n"
        ),
        None
    );
}

#[test]
fn rust_handlers_with_a_return_type_are_scanned() {
    let unit = r#"
fn ioctl(cmd: u32) -> Result<()> {
    match cmd {
        0x10 => Ok(()),
        _ => Err(ENOTTY),
    }
}
"#;
    let pair = r#"
fn ioctl(cmd: u32) -> Result<i32, Errno> {
    match cmd {
        0x11 => Ok(0),
        _ => Err(ENOTTY),
    }
}
"#;
    let generic = r#"
fn dev_ioctl<T: Ops>(dev: &T, cmd: u32) -> Result<Vec<(u8, u8)>, Errno>
where
    T: Send,
{
    route(dev, cmd)
}
fn route<T>(dev: &T, cmd: u32) -> Result<Vec<(u8, u8)>, Errno> where T: Send, T: Sync {
    match cmd {
        0x12 => Ok(Vec::new()),
        _ => Err(ENOTTY),
    }
}
"#;
    assert_eq!(rows(&[("main.rs", unit)]), ["ioctl\t-\t0x10"]);
    assert_eq!(rows(&[("main.rs", pair)]), ["ioctl\t-\t0x11"]);
    assert_eq!(rows(&[("main.rs", generic)]), ["ioctl\t-\t0x12"]);
    for code in [unit, pair, generic] {
        assert!(rust_ioctl_handler(code).is_some(), "{code}");
    }
}

#[test]
fn a_rebound_offset_variable_gives_no_numbers() {
    let shadowed = r#"
fn ioctl(cmd: u32) -> Result {
    if cmd > 0xc000_0000 {
        let nr = cmd.wrapping_sub(0xc000_4c00);
        match nr {
            1 => return a(),
            _ => {}
        }
    } else {
        let nr = cmd.wrapping_sub(0x4000_4c00);
        match nr {
            2 => return b(),
            _ => {}
        }
    }
    Err(ENOTTY)
}
"#;
    let reassigned = r#"
fn ioctl(cmd: u32) -> Result {
    let mut nr = cmd.wrapping_sub(0xc000_4c00);
    nr = other(cmd);
    match nr {
        3 => Ok(()),
        _ => Err(ENOTTY),
    }
}
"#;
    assert_eq!(rows(&[("main.rs", shadowed)]), Vec::<String>::new());
    assert_eq!(rows(&[("main.rs", reassigned)]), Vec::<String>::new());
}

#[test]
fn a_dispatch_function_is_followed_only_when_it_is_unique() {
    let code = r#"
mod a {
    pub fn dispatch(cmd: u32) -> Result {
        match cmd {
            0x21 => Ok(()),
            _ => Err(ENOTTY),
        }
    }
}
mod b {
    pub fn dispatch(cmd: u32) -> Result {
        match cmd {
            0x22 => Ok(()),
            _ => Err(ENOTTY),
        }
    }
}
fn ioctl(cmd: u32) -> Result {
    b::dispatch(cmd)
}
fn other_ioctl(cmd: u32) -> Result {
    dispatch(cmd)
}
"#;
    assert_eq!(rows(&[("main.rs", code)]), Vec::<String>::new());
    assert_eq!(rust_ioctl_handler(code), None);
    // A path that may lead out of the file is not followed either.
    let outside = r#"
fn dispatch(cmd: u32) -> Result {
    match cmd {
        0x23 => Ok(()),
        _ => Err(ENOTTY),
    }
}
fn ioctl(cmd: u32) -> Result {
    other::dispatch(cmd)
}
"#;
    assert_eq!(rows(&[("main.rs", outside)]), Vec::<String>::new());
    assert_eq!(rust_ioctl_handler(outside), None);
    let local = outside.replace("other::dispatch", "self::dispatch");
    assert_eq!(rows(&[("main.rs", &local)]), ["ioctl\t-\t0x23"]);
    assert!(rust_ioctl_handler(&local).is_some());
}

#[test]
fn a_parameter_shadowed_in_a_block_resolves_to_no_parent() {
    let procfs = r#"
use lunar::procfs::Dir;
fn fill(d: &mut Dir) -> Result {
    {
        let d = Dir::new(c"inner")?;
        let _ = d;
    }
    d.add_file(c"x", Perm::READ_ONLY, &DATA)?;
    Ok(())
}
"#;
    assert_eq!(
        rows(&[("main.rs", procfs)]),
        ["proc\t?/x\t0444", "proc\tinner/\t-"]
    );
    // A debugfs file under an unknown directory is left to the hand list.
    let debugfs = r#"
use lunar::debugfs::ResidentDir;
fn fill(d: &ResidentDir) {
    {
        let d = ResidentDir::new(c"inner", None);
        let _ = d;
    }
    d.create_u32(c"x", Perm::DEFAULT, ptr);
}
"#;
    assert_eq!(rows(&[("main.rs", debugfs)]), ["debugfs\tinner/\t-"]);
}

#[test]
fn the_handler_fallback_reads_tokens_across_line_breaks() {
    let method = "fn a_ioctl(cmd: u32) -> u32 {\n    cmd\n        .wrapping_sub(BASE)\n}";
    assert!(rust_ioctl_handler(method).is_some());
    assert!(
        rust_ioctl_handler(
            "fn a_ioctl(cmd: u32) -> Result<()> {\n    run(cmd)\n}\n\
             fn run(cmd: u32) -> Result<()> {\n    let nr = cmd\n        . wrapping_sub (BASE);\n    go(nr)\n}\n"
        )
        .is_some()
    );
    assert!(rust_ioctl_handler(
        "fn a_ioctl(cmd: u32) -> i32 {\n    match\n        cmd\n    {\n        _ => 0,\n    }\n}"
    )
    .is_some());
}

#[test]
fn ioctl_handlers_and_interface_patterns_are_reported_per_file() {
    let main = "// proc! in a comment\nuse lunar::procfs::Dir;\nlunar::sysfs! { NODES { value: Value } }\nfn a_ioctl(cmd: u32) -> u32 {\n    cmd.wrapping_sub(BASE)\n}\nconst X: &str = \"debugfs!\";\n";
    let sources = [
        Source {
            path: "main.rs".into(),
            text: main.into(),
        },
        Source {
            path: "plain.rs".into(),
            text: "fn f() {}\n".into(),
        },
        Source {
            path: "patches/p.rs".into(),
            text: "lunar::sysfs! {}\n".into(),
        },
    ];
    let facts = abi(&sources);
    let paths: Vec<&str> = facts.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["main.rs"]);
    let file = &facts.files[0];
    assert_eq!(file.ioctl_handler, Some(4));
    let hit = |key: &str, line, pattern: &str| AbiPattern {
        key: key.into(),
        pattern: pattern.into(),
        line,
    };
    // A pattern in a comment is blanked; one in a string literal counts, as lunar reads it.
    assert_eq!(
        file.patterns,
        [
            hit("sysfs", 3, "sysfs!"),
            hit("proc", 2, "procfs::"),
            hit("debugfs", 7, "debugfs!"),
        ]
    );
}

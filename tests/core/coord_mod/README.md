# Read-only layer test of the lunar core, module · lunar 核心只读层测试（模块）

Test fixture for the Rust facade of core/stats, core/state, core/ctx and
core/boost in a loadable module: at load time it uses counters!, a stats
directory, file and timed section, a state subscription, a category provider
that reports game, the task and process context, the scene hint, which it claims
and sets on the loading task, and every boost call; unloading drops them all. A
facade body compiled into the module that calls a C function the kernel does not
export makes the module fail to link.<br>
<sub>在可加载模块中测试 `core/stats`、`core/state`、`core/ctx` 和 `core/boost` 的 Rust 门面。加载时使用 `counters!`、统计目录、统计文件、计时区段、状态订阅、报告 `game` 的类别提供者、任务和进程上下文以及每个 boost 调用，还会认领场景提示并将其设置到执行加载的任务上。卸载时释放这些资源。如果编入模块的门面实现调用了内核未导出的 C 函数，模块就无法链接。</sub>

# Extension area test, built in · 扩展区测试（内建）

Test fixture for core/ext: a built-in Rust feature with a task, a process and a
run-queue area and every callback. It writes a per-object check word at fork,
verifies it when the task is freed, counts exec and reports the counters in
/proc/lunar_ext_test. Every task also owns a heap value, published at fork and
taken back and dropped when the task is freed.<br>
<sub>`core/ext` 的测试特性。它以内建 Rust 特性的形式使用任务、进程和运行队列扩展区以及所有回调。它在 fork 时为每个对象写入校验字，在任务释放时验证校验字，对 exec 计数，并在 `/proc/lunar_ext_test` 中报告这些计数。每个任务还拥有一个堆上的值，在 fork 时发布，并在任务释放时取回并销毁。</sub>

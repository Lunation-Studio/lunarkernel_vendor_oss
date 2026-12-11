# Extension area test, module · 扩展区测试（模块）

Test fixture for core/ext: a C module with a task, a process and a CPU area. At
load time it counts the live tasks, processes and CPUs whose area is not zero,
prints the counts and fills every area with a pattern, so that a reload shows
whether the areas were zeroed again.<br>
<sub>`core/ext` 的测试模块，用 C 实现，使用任务、进程和 CPU 扩展区。加载时统计有多少存活的任务、进程和 CPU 的扩展区非零，打印计数，然后用固定模式填充所有扩展区。再次加载时即可看出扩展区是否重新清零。</sub>

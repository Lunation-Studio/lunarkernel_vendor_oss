# Xiaomi MPAM arch and policy (Rust) · 小米 MPAM 架构与策略（Rust）

Task and CPUCP cache PARTIDs of the Xiaomi stock MPAM modules. The policy
consumes android_vh_cgroup_attach, android_vh_is_fpsimd_save and
android_rvh_sched_fork. The task PARTID uses task_struct.android_oem_data1[5].
CPUCP uses Qualcomm SCMI protocol 0x80.<br>
<sub>小米原厂 MPAM 模块的任务和 CPUCP 缓存 PARTID。策略使用 android_vh_cgroup_attach、android_vh_is_fpsimd_save 和 android_rvh_sched_fork。任务 PARTID 使用 task_struct.android_oem_data1[5]。CPUCP 使用高通 SCMI 协议 0x80。</sub>

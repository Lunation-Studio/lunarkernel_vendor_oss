# oems/xiaomi/power/powersave: Xiaomi powersave (Rust) · 小米省电（Rust）

Per-possible-CPU maximum-frequency QoS requests, descending frequency-index
limits, and ordered asynchronous boost/limit updates. Keeps the stock
/sys/powersave ABI, signed boost display, original C-string lengths and rate
arithmetic. Deliberately retains duplicate-frequency zero tails.<br>
<sub>为每个可能存在的 CPU 提交最高频率 QoS 请求，按降序频率索引限频，并按顺序异步更新 boost和限制值。保留原厂的 `/sys/powersave` ABI、带符号的 boost 显示、原有的 C 字符串长度和速率计算方式。有意保留重复频率留下的尾部零值。</sub>

Safety deviations: literal strings replace unsafe printf formats; malformed CPU
tokens are ignored; CPUs above seven cannot trap the LIMIT worker; related masks
use actual membership and bounded forward progress; policy references, requests,
workqueue and kobject references are rolled back and released; mutex
serialization orders mailbox writes and work messages. Failed module
initialization returns an error instead of false success. Builtin initialization
retries unavailable cpufreq providers after 1250 jiffies, so module-provided
frequency drivers can appear after initcalls.<br>
<sub>安全上的差异：用字面字符串替换不安全的 printf 格式；格式不对的 CPU 记号被忽略；编号大于 7 的 CPU 不能让 LIMIT 工作线程卡住；关联掩码按实际成员计算并保证有限步内前进；策略引用、请求、工作队列和 kobject 引用都会回滚并释放；互斥锁给邮箱写入和工作消息定序。模块初始化失败返回错误，不再假装成功。内建初始化在 1250 jiffies 后重试暂不可用的 cpufreq 提供方，以便模块提供的调频驱动在 initcall 之后出现。</sub>

The android17-6.18 build uses module mode and matches the stock module's
interface and behavior.<br>
<sub>android17-6.18 的构建采用模块模式，接口和行为与原厂模块相同。</sub>

## Interface · 接口

- `/sys/powersave/boost`
- `/sys/powersave/limit_buf`

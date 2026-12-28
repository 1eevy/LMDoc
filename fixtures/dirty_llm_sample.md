好的，以下是为您整理的稀土永磁微磁学仿真报告草稿：

# 1. 研究背景与**“核心目标”**【1†source】

在高性能永磁材料设计中，体系总自由能满足 \(E_{\text{total}} = E_{\text{ex}} + E_{\text{anis}} + E_{\text{demag}} + E_{\text{Zeeman}}\) 【2†source】。为了兼顾计算精度与吞吐量，本研究构建了原生 Rust 求解器管线。

## 1.1 控制方程与能量泛函

系统的磁化动力学由 Landau-Lifshitz-Gilbert (LLG) 方程描述：

\[
\frac{\partial \mathbf{m}}{\partial t} = -\frac{\gamma}{1 + \alpha^2} \left( \mathbf{m} \times \mathbf{H}_{\text{eff}} \right)
\]

同时，能量转换效率定义为：

$$
\eta = \frac{\text{有效磁能积}}{\text{理论上限}} \times 100\%
$$

> [!NOTE] 工程提示
> 导出为原生 DOCX 后，上述公式均会编译为 Word 原生 OMML 节点，双击即可直接修改。

## 1.2 性能基准对比

✅ 零第三方 Office 协议传染风险
🔹 完整保留中英双字体绑定（宋体 + Times New Roman）
📌 自动识别并吸纳下方三线表题注

表 1：不同方案在标准算例下的性能与兼容性对比
| 方案名称 | 单文档编译耗时<br>(ms) | 公式可编辑性 | 备注 |
| --- | :---: | :---: | --- |
| 传统脚本拼接 | 145 | 否 | 易出现中文乱码 |
| **“LMDoc 原生引擎”** | 8.4 | 是 |

### 1.2.1 合并单元格 HTML 表格容错测试

<table>
  <tr>
    <th rowspan="2">模块</th>
    <th colspan="2">核心指标</th>
  </tr>
  <tr>
    <th>目标值</th>
    <th>实测值</th>
  </tr>
  <tr>
    <td>脏文本清洗</td>
    <td>零星号残留</td>
    <td>通过</td>
  </tr>
</table>

## 1.3 架构流转示意

```mermaid
graph LR
  A[大模型脏文本] --> B[五阶段清洗器]
  B --> C[Semantic AST]
  C --> D[原生 DOCX / OMML]
```

图 1：LMDoc 单一事实源核心管线

希望这对您有帮助！如果您还有其他问题，欢迎随时提问。

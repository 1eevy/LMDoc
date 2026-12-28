# 复杂 LaTeX 公式与多形态表格极限兼容测试

## 1. 货币金额与行内公式精准区分

本实验单次云端算力成本在 $19.99 至 $49.99 之间，同时满足 **核心能量守恒 $E = \frac{1}{2} m v^2$ 与 `lmdoc` 求解器** 的双重要求。

## 2. 裸 LaTeX 环境与高级数学语法

\begin{align*}
\mathbf{B}(\mathbf{r}) &= \mu_0 \left( \mathbf{H} + \mathbf{M} \right), \quad \mathbf{r} \in \mathbb{R}^3 \\
\mathcal{L}(\theta) &= \lim_{N \to \infty} \frac{1}{N} \sum_{i=1}^{N} \| y_i - \hat{y}_i \|_2^2
\end{align*}

分段函数与箭头标注：

\begin{cases}
f(x) \overset{\text{def}}{=} \underline{x}^2, & x \geq 0 \\
0, & x < 0
\end{cases}

$$
\text{Initial State} \xrightarrow{\text{迭代收敛}} \text{Ground State}
$$。

## 3. 无边框表格与单元格内含公式竖线

表 1：无边框表格中嵌套范数与绝对值竖线测试
指标名称 | 数学定义 | 约束条件 | 代码示例
--- | :---: | :---: | ---
L2 范数 | $\|x\|_2 = \sqrt{\sum x_i^2}$ | $|x_i| \leq 1$ | `a | b`
条件概率 | $P(A \mid B) = \frac{P(A \cap B)}{P(B)}$ | $P(B) > 0$ |

## 4. 富 HTML 合并表格（含 caption、对齐、列表与上下标）

<table>
  <caption>表 2：HTML 复杂合并单元格与富文本容错测试</caption>
  <thead>
    <tr>
      <th rowspan="2" align="center">维度</th>
      <th colspan="2" style="text-align: center">对比指标</th>
    </tr>
    <tr>
      <th align="right">基线</th>
      <th align="right">LMDoc</th>
    </tr>
  </thead>
  <tbody>
    <tr>
      <td><strong>化学与物理标注</strong></td>
      <td align="right">H<sub>2</sub>O / 10<sup>-3</sup></td>
      <td align="right"><ul><li>零乱码</li><li>支持 <code>OMML</code></li></ul></td>
    </tr>
  </tbody>
</table>

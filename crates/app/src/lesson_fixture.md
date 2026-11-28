# Conditional probability

A test for a disease is right $99\%$ of the time, and $1\%$ of people have the disease. Bayes' rule turns what we know, $P(+ \mid D)$, into what we want, $P(D \mid +)$ [[f_0123456789ab/p. 12/Week 6 slides.pdf]].

$$
P(D \mid +) = \frac{P(+ \mid D)\,P(D)}{P(+ \mid D)\,P(D) + P(+ \mid \neg D)\,P(\neg D)} = \frac{0.99 \times 0.01}{0.99 \times 0.01 + 0.01 \times 0.99} = \frac{1}{2}
$$

So a positive test means only even odds. The sum over both cases, $\sum_{d} P(+ \mid d)\,P(d)$, is the chance of a positive test at all [[f_0123456789ab/p. 12/Week 6 slides.pdf]].

A simulation agrees:

```python
import random

def positive_rate(trials: int) -> float:
    sick = sum(random.random() < 0.01 for _ in range(trials))
    return sick / trials
```

The same count in C, C++ and JavaScript:

```c
int count(const int *xs, int n) {
    int total = 0;
    for (int i = 0; i < n; i++) total += xs[i] > 0;
    return total;
}
```

```cpp
#include <vector>
auto count(const std::vector<int>& xs) { return std::count_if(xs.begin(), xs.end(), [](int x) { return x > 0; }); }
```

```javascript
const count = (xs) => xs.filter((x) => x > 0).length; // the sum of the positives
```

A matrix and its inverse: $A = \begin{pmatrix} 2 & 1 \\ 1 & 1 \end{pmatrix}$ and $A^{-1} = \begin{pmatrix} 1 & -1 \\ -1 & 2 \end{pmatrix}$.

$$
f(x) = \begin{cases} \sqrt{x} & x \ge 0 \\ \int_x^0 e^{-t^2}\,dt & x < 0 \end{cases}
$$

条件付き確率は「ある事が起きたとき」の確率です。条件概率是在已知某事发生时的概率。조건부 확률은 어떤 일이 일어났을 때의 확률입니다。 🎲 Roll a die: $P(\text{six}) = \tfrac{1}{6}$ [[https://en.wikipedia.org/wiki/Conditional_probability]].

A test for a disease is right $99\%$ of the time, and $1\%$ of people have the disease. Bayes' rule turns what we know, $P(+ \mid D)$, into what we want, $P(D \mid +)$ [[f_0123456789ab/p. 12/Week 6 slides.pdf]].

$$
P(D \mid +) = \frac{P(+ \mid D)\,P(D)}{P(+ \mid D)\,P(D) + P(+ \mid \neg D)\,P(\neg D)}
$$

A positive test is less sure than it sounds. The sum over both cases, $\sum_{d} P(+ \mid d)\,P(d)$, is the chance of a positive test at all [[f_0123456789ab/p. 12/Week 6 slides.pdf]].

A simulation of many people gives the same answer as the formula:

```python
import random

def chance_sick_if_positive(people: int = 100_000) -> float:
    sick_and_positive = positive = 0
    for _ in range(people):
        sick = random.random() < 0.01
        tested_positive = random.random() < (0.99 if sick else 0.01)
        positive += tested_positive
        sick_and_positive += sick and tested_positive
    return sick_and_positive / positive  # about 0.5
```

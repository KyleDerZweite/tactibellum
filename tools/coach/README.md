# Coaching models

Run from the repository root with Python 3.11 or newer. Training and tests use the standard library.

```sh
systemd-run --user --scope -p MemoryMax=2G -p MemorySwapMax=0 python3 tools/coach/pipeline.py
PYTHONPATH=tools/coach python3 -m unittest discover -s tools/coach
```

The local archive contains 57 build 2386 duels. Split by battle before fitting (40 train, 9 validation, 8 test). Both seats stay together. The 750 transitions pair a post-fight observation with the next deployment. New squads can include reinforcement drops. The target measures observed additions, not optimal purchases.

The two perspectives share the same players and produce symmetric results. On 112 test transitions with additions, contextual logistic models recovered 43.6% of added unit types in the top three. Global frequencies recovered 35.3%. At rank one, the global prior did better (30.4% versus 25.0%). Live boards can already contain partial purchases, so these metrics do not measure live accuracy.

Match value uses the final recorded fight as a proxy and skips missing terminal results. On 116 test transitions the HP baseline scored 0.1796 Brier versus 0.2014 for logistic regression. Lower is better. Keep value offline until it improves on HP across more matches.

See [model.json](model.json) for coefficients, validation choices and metrics. The reproducibility test retrains and compares the complete artifact.

| System | Accuracy | Macro-F1 | Legit FP rate | Fraud FN rate | ECE | en macro-F1 | hi-Latn macro-F1 | p50 latency (ms) | Peak RSS (MB) |
|---|---|---|---|---|---|---|---|---|---|
| TF-IDF + logistic regression (trained on v0.1 train) | 0.8611 | 0.8501 | 0.6 | 0.0467 | 0.1859 | 0.7218 | 0.9663 | 0.31 | 441.8 |
| NETRA-BEC v0.1 (fine-tuned XLM-R Base; test blind at evaluation time) | 0.8139 | 0.76 | 0.9667 | 0.03 | 0.1724 | 0.7484 | 0.7872 | 28.7 | 1124.1 |
| Laya English zero-shot (@receptron/laya 0.2.0, receptron/laya-onnx@d42786b) | 0.5639 | 0.5265 | 0.4 | 0.1433 | 0.1246 | 0.6349 | 0.401 | 1834.1 | 1906 |
| Laya multilingual zero-shot (Python reference, convaiinnovations/laya@246177e multilingual/) | 0.4 | 0.3384 | 0.3833 | 0.47 | 0.4328 | 0.3448 | 0.3374 | 251.0 | 5607.3 |

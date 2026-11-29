"""NETRA-BEC 0.3 model: pretrained multilingual encoder + task-specific heads.

Heads (each optional, so the same class builds shared multi-task and separate models):
  phishing    2-way softmax   (Task A; MeAJOR public labels)
  intent      11-way softmax  (Task B; taxonomy v2)
  indicators  11 sigmoids     (Task C; taxonomy v2, multi-label)
Pooling: attention-masked mean over the last hidden layer.
Business-context anomalies are deliberately NOT a head (D-036): they need trusted records.
"""

from __future__ import annotations

import torch
from torch import nn

from netra_gold.schema_v2 import INDICATORS, INTENTS

PHISHING_LABELS = ("benign", "phishing")
HEAD_SIZES = {"phishing": len(PHISHING_LABELS), "intent": len(INTENTS), "indicators": len(INDICATORS)}


class NetraBec(nn.Module):
    def __init__(self, encoder: nn.Module, hidden: int, heads: list[str], dropout: float = 0.1):
        super().__init__()
        self.encoder = encoder
        self.head_names = list(heads)
        self.drop = nn.Dropout(dropout)
        self.heads = nn.ModuleDict({h: nn.Linear(hidden, HEAD_SIZES[h]) for h in heads})

    def forward(self, input_ids: torch.Tensor, attention_mask: torch.Tensor) -> dict[str, torch.Tensor]:
        h = self.encoder(input_ids=input_ids, attention_mask=attention_mask).last_hidden_state
        m = attention_mask.unsqueeze(-1).to(h.dtype)
        pooled = self.drop((h * m).sum(1) / m.sum(1).clamp(min=1.0))
        return {name: head(pooled) for name, head in self.heads.items()}

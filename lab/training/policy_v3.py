"""Prio 5b: Factorized Policy + Value Imitation on pretrained Board-Encoder v3.

Architecture:
- Shared Backbone: MultiTaskEncoder (Board-Encoder v3) over board_units, board_effects,
  round_offers tokens, and global decision context (supply, deployments, HP, towers).
- Factorized Action Heads (with strict legal masks):
  1. action_type_head: distribution over legal Plan action types (incl. round-0
     choose_advance_team and end_turn).
  2. target_head (conditioned on action_type):
     - Pointer-Attention over board tokens for board-target actions
       (upgrade_unit, move, use_equipment, sell_unit, release_commander_skill on unit/construction).
     - Masked logits over legal catalog/offer IDs for catalog/offer actions
       (choose_advance_team, pick_card, unlock_unit, buy_place, upgrade_tech,
        release_contraption, tower_skill, active_blueprint, strengthen_tower).
  3. spatial_head (conditioned on action_type + target):
     - Scores all legal (x, y, rot) candidates from Plan spatial helpers (Top-K capable).
- Value Head: co-trained round_win_prob + match_win_prob (BCE).
- Colab-T4-ready: automatic bf16 / fp16+GradScaler, pre-packed RAM tensors,
  per-epoch checkpoint resume, and ONNX export for fast CPU rollouts.
"""

import argparse
import copy
import json
from pathlib import Path
import random

import torch
from torch import nn
from torch.nn import functional as F

from .v3_scale import SCALE_WIDTH, MultiTaskEncoder, amp_setup, transform_scale

ACTION_TYPES = (
    "choose_advance_team",
    "pick_card",
    "unlock_unit",
    "buy_place",
    "move",
    "upgrade_unit",
    "upgrade_tech",
    "use_equipment",
    "release_contraption",
    "release_commander_skill",
    "tower_skill",
    "active_blueprint",
    "strengthen_tower",
    "sell_unit",
    "end_turn",
)
ACTION_TYPE_TO_ID = {name: i for i, name in enumerate(ACTION_TYPES)}
NUM_ACTION_TYPES = len(ACTION_TYPES)

BOARD_TARGET_ACTIONS = frozenset(
    ("move", "upgrade_unit", "use_equipment", "sell_unit")
)
SPATIAL_ACTIONS = frozenset(
    ("buy_place", "move", "release_contraption", "release_commander_skill")
)
MASKED_AUDIT_ACTIONS = frozenset(("concede", "repeated_move"))

# Asymmetric Left/Right token pairs swapped under horizontal reflection (x -> -x).
LR_SWAP_PAIRS = (
    ("left_tower", "right_tower"),
    ("LeftTower", "RightTower"),
    ("left_flank", "right_flank"),
    ("FlankLeft", "FlankRight"),
    ("tower_0", "tower_1"),
)

# Global context vector dimension:
# [round/10, self_hp/4000, enemy_hp/4000, self_supply/1000, self_deployments/5,
#  self_tower_left/3, self_tower_right/3, enemy_tower_left/3, enemy_tower_right/3,
#  tower_debuff_left, tower_debuff_right, is_round_0]
GLOBAL_CTX_DIM = 12


def swap_lr_name(name: str) -> str:
    """Swap asymmetric Left/Right references in a modifier or action name."""
    for left, right in LR_SWAP_PAIRS:
        if left in name:
            return name.replace(left, right)
        if right in name:
            return name.replace(right, left)
    return name


def mirror_step_tensors(
    units: torch.Tensor,
    global_ctx: torch.Tensor,
    spatial_cands: torch.Tensor,
) -> tuple[torch.Tensor, torch.Tensor, torch.Tensor]:
    """Horizontally mirror (x -> -x) board units, global context, and spatial candidates.

    - Board units/effects: x -> -x via transform_scale(..., flip=True, swap=False).
    - Global context: swap self_tower_left <-> self_tower_right (idx 5, 6),
      enemy_tower_left <-> enemy_tower_right (idx 7, 8),
      tower_debuff_left <-> tower_debuff_right (idx 9, 10).
    - Spatial candidates [..., 3] = (x, y, rot): x -> -x.
    """
    u_mir = transform_scale(units, flip=True, swap=False)
    ctx_mir = global_ctx.clone()
    ctx_mir[..., 5], ctx_mir[..., 6] = global_ctx[..., 6], global_ctx[..., 5]
    ctx_mir[..., 7], ctx_mir[..., 8] = global_ctx[..., 8], global_ctx[..., 7]
    ctx_mir[..., 9], ctx_mir[..., 10] = global_ctx[..., 10], global_ctx[..., 9]
    cand_mir = spatial_cands.clone()
    cand_mir[..., 0] = -cand_mir[..., 0]
    return u_mir, ctx_mir, cand_mir


def step_loss_masks(
    action_type_name: str,
    *,
    is_repeated_move: bool = False,
    is_default_landing: bool = False,
) -> tuple[bool, bool, bool]:
    """Return (train_type, train_target, train_spatial) masks for audit edge cases.

    - Concede & repeated_move no-ops: masked out of all policy losses.
    - Default landing (BuyUnit { position: None }): train type & target, mask spatial.
    """
    if action_type_name in MASKED_AUDIT_ACTIONS or is_repeated_move:
        return False, False, False
    if action_type_name == "end_turn":
        return True, False, False
    train_spatial = (action_type_name in SPATIAL_ACTIONS) and (not is_default_landing)
    return True, True, train_spatial


def masked_cross_entropy(
    logits: torch.Tensor,
    targets: torch.Tensor,
    legal_mask: torch.Tensor,
    sample_mask: torch.Tensor | None = None,
) -> torch.Tensor:
    """Cross-entropy strictly over legal options (illegal logits set to -1e9)."""
    valid = legal_mask.any(dim=-1)
    if sample_mask is not None:
        valid = valid & sample_mask.bool()
    if not valid.any():
        return logits.sum() * 0.0
    masked_logits = logits[valid].masked_fill(~legal_mask[valid].bool(), -1e9)
    return F.cross_entropy(masked_logits, targets[valid].long())


class PolicyValueNet(nn.Module):
    """Factorized Policy + Value network on top of Board-Encoder v3."""

    def __init__(
        self,
        vocab_size: int,
        catalog_size: int,
        width: int = 64,
        dropout: float = 0.15,
        pretrained_encoder: MultiTaskEncoder | None = None,
    ):
        super().__init__()
        self.width = width
        self.catalog_size = catalog_size
        self.backbone = (
            pretrained_encoder
            if pretrained_encoder is not None
            else MultiTaskEncoder(vocab_size, width=width, dropout=dropout)
        )
        self.ctx_proj = nn.Sequential(
            nn.Linear(GLOBAL_CTX_DIM, width),
            nn.GELU(),
            nn.Linear(width, width),
        )
        self.state_proj = nn.Sequential(
            nn.Linear(5 * width, 2 * width),
            nn.GELU(),
            nn.Dropout(dropout),
            nn.Linear(2 * width, width),
            nn.GELU(),
        )

        # 1. Action-type head
        self.action_type_head = nn.Linear(width, NUM_ACTION_TYPES)
        self.action_type_emb = nn.Embedding(NUM_ACTION_TYPES, width)

        # 2. Target heads (conditioned on action_type)
        # 2a. Pointer attention over board tokens
        self.ptr_query = nn.Linear(2 * width, width)
        self.ptr_key = nn.Linear(width, width)
        # 2b. Catalog / offer logits
        self.catalog_head = nn.Sequential(
            nn.Linear(2 * width, width),
            nn.GELU(),
            nn.Linear(width, catalog_size),
        )
        self.catalog_emb = nn.Embedding(catalog_size, width)

        # 3. Spatial head (conditioned on action_type + target)
        # Scores candidate (x/300, y/300, rot) vectors
        self.spatial_cand_proj = nn.Sequential(
            nn.Linear(3, width),
            nn.GELU(),
            nn.Linear(width, width),
        )
        self.spatial_query = nn.Linear(3 * width, width)

        # 4. Value head: [round_win_logit, match_win_logit]
        self.value_head = nn.Sequential(
            nn.Linear(width, width),
            nn.GELU(),
            nn.Linear(width, 2),
        )

    def encode_state(self, units: torch.Tensor, global_ctx: torch.Tensor):
        pooled, tokens = self.backbone.encode_tokens(units)
        ctx = self.ctx_proj(global_ctx)
        state = self.state_proj(torch.cat([pooled, ctx], dim=-1))
        return state, tokens

    def forward(
        self,
        units: torch.Tensor,
        global_ctx: torch.Tensor,
        action_type_ids: torch.Tensor,
        target_is_board: torch.Tensor,
        target_ids: torch.Tensor,
        spatial_cands: torch.Tensor,
    ):
        """Forward pass returning logits for all factorized heads + value head.

        Args:
            units: [B, T, SCALE_WIDTH]
            global_ctx: [B, GLOBAL_CTX_DIM]
            action_type_ids: [B] ground-truth (or sampled) action type for conditioning
            target_is_board: [B] bool, True if target is a board token index
            target_ids: [B] target token index (if board) or catalog ID (if catalog)
            spatial_cands: [B, K, 3] candidate (x, y, rot) triples
        """
        state, tokens = self.encode_state(units, global_ctx)
        type_logits = self.action_type_head(state)
        value_logits = self.value_head(state)

        type_cond = torch.cat([state, self.action_type_emb(action_type_ids.long())], dim=-1)

        # Pointer logits over board tokens [B, T]
        q_ptr = self.ptr_query(type_cond).unsqueeze(1)
        k_ptr = self.ptr_key(tokens)
        board_target_logits = (q_ptr * k_ptr).sum(dim=-1) / (self.width**0.5)

        # Catalog / offer target logits [B, C]
        catalog_target_logits = self.catalog_head(type_cond)

        # Target embedding for spatial conditioning
        batch_idx = torch.arange(len(units), device=units.device)
        safe_board_idx = target_ids.long().clamp(0, max(0, tokens.shape[1] - 1))
        safe_cat_idx = target_ids.long().clamp(0, self.catalog_size - 1)
        board_emb = tokens[batch_idx, safe_board_idx]
        cat_emb = self.catalog_emb(safe_cat_idx)
        target_emb = torch.where(
            target_is_board.bool().unsqueeze(-1), board_emb, cat_emb
        )

        # Spatial candidate scoring [B, K]
        cand_norm = spatial_cands.clone()
        cand_norm[..., 0:2] = cand_norm[..., 0:2] / 300.0
        cand_feat = self.spatial_cand_proj(cand_norm)
        q_sp = self.spatial_query(torch.cat([type_cond, target_emb], dim=-1)).unsqueeze(1)
        spatial_logits = (q_sp * cand_feat).sum(dim=-1) / (self.width**0.5)

        return {
            "action_type_logits": type_logits,
            "board_target_logits": board_target_logits,
            "catalog_target_logits": catalog_target_logits,
            "spatial_logits": spatial_logits,
            "value_logits": value_logits,
        }


def load_pretrained_v3_backbone(ckpt_path: Path, device: str = "cpu") -> MultiTaskEncoder:
    """Load a pretrained Board-Encoder v3 checkpoint from 5a (`best_v3.pt` or `best_hybrid.pt`)."""
    ckpt = torch.load(ckpt_path, map_location=device, weights_only=False)
    enc = MultiTaskEncoder(
        ckpt["vocab_size"],
        width=ckpt.get("width", 64),
        dropout=ckpt.get("dropout", 0.15),
    )
    state = ckpt.get("state_dict", ckpt.get("best_state", ckpt.get("model")))
    if ckpt.get("kind") == "hybrid":
        sub = {
            k[len("encoder.") :]: v
            for k, v in state.items()
            if k.startswith("encoder.")
        }
        enc.load_state_dict(sub)
    else:
        enc.load_state_dict(state)
    return enc


def compute_policy_value_loss(outputs: dict, batch: dict) -> tuple[torch.Tensor, dict]:
    """Compute masked factorized policy loss + value BCE loss."""
    type_loss = masked_cross_entropy(
        outputs["action_type_logits"],
        batch["action_type"],
        batch["legal_action_types"],
        batch["mask_type"],
    )
    board_mask = batch["mask_target"] & batch["target_is_board"]
    cat_mask = batch["mask_target"] & (~batch["target_is_board"])
    board_loss = masked_cross_entropy(
        outputs["board_target_logits"],
        batch["target_id"],
        batch["legal_board_targets"],
        board_mask,
    )
    cat_loss = masked_cross_entropy(
        outputs["catalog_target_logits"],
        batch["target_id"],
        batch["legal_catalog_targets"],
        cat_mask,
    )
    spatial_loss = masked_cross_entropy(
        outputs["spatial_logits"],
        batch["spatial_target"],
        batch["legal_spatial"],
        batch["mask_spatial"],
    )

    val_mask = batch["mask_value"].bool()
    if val_mask.any():
        round_val_loss = F.binary_cross_entropy_with_logits(
            outputs["value_logits"][val_mask, 0], batch["round_win"][val_mask]
        )
        match_val_loss = F.binary_cross_entropy_with_logits(
            outputs["value_logits"][val_mask, 1], batch["match_win"][val_mask]
        )
        val_loss = 0.5 * (round_val_loss + match_val_loss)
    else:
        val_loss = outputs["value_logits"].sum() * 0.0

    total = type_loss + board_loss + cat_loss + spatial_loss + 0.5 * val_loss
    return total, {
        "total": float(total.detach()),
        "type": float(type_loss.detach()),
        "board_target": float(board_loss.detach()),
        "catalog_target": float(cat_loss.detach()),
        "spatial": float(spatial_loss.detach()),
        "value": float(val_loss.detach()),
    }


def train_policy(
    packed: dict,
    *,
    backbone_ckpt: Path | None = None,
    freeze_backbone_epochs: int = 1,
    epochs: int = 5,
    batch_size: int = 64,
    lr: float = 1e-3,
    width: int = 64,
    dropout: float = 0.15,
    mirror_aug: bool = True,
    device: str = "cpu",
    save_dir: Path | None = None,
    resume: bool = False,
    max_steps: int | None = None,
    seed: int = 42,
):
    """Train PolicyValueNet with T4-ready AMP, mirror augmentation, and checkpoint resume."""
    torch.manual_seed(seed)
    rng = random.Random(seed)
    vocab_size = packed["vocab_size"]
    catalog_size = packed["catalog_size"]

    pretrained = (
        load_pretrained_v3_backbone(backbone_ckpt, device="cpu")
        if backbone_ckpt and backbone_ckpt.exists()
        else None
    )
    if pretrained is not None:
        width = pretrained.width
    model = PolicyValueNet(
        vocab_size=vocab_size,
        catalog_size=catalog_size,
        width=width,
        dropout=dropout,
        pretrained_encoder=pretrained,
    ).to(device)
    opt = torch.optim.AdamW(model.parameters(), lr=lr, weight_decay=0.01)
    amp_ctx, scaler, amp_dtype = amp_setup(device)

    start_epoch = 0
    best_loss = float("inf")
    best_state = copy.deepcopy(model.state_dict())
    ckpt_path = save_dir / "checkpoint_policy_v3.pt" if save_dir else None
    best_path = save_dir / "best_policy_v3.pt" if save_dir else None
    if save_dir:
        save_dir.mkdir(parents=True, exist_ok=True)
    if resume and ckpt_path and ckpt_path.exists():
        ckpt = torch.load(ckpt_path, map_location=device, weights_only=False)
        model.load_state_dict(ckpt["model"])
        opt.load_state_dict(ckpt["optimizer"])
        if "scaler" in ckpt and scaler.is_enabled():
            scaler.load_state_dict(ckpt["scaler"])
        start_epoch = ckpt["epoch"]
        best_loss = ckpt["best_loss"]
        best_state = ckpt["best_state"]

    train_data = packed["train"]
    n_train = len(train_data["action_type"])
    steps_done = 0
    last_metrics = {}

    for epoch in range(start_epoch, epochs):
        # Optional backbone warmup freeze
        freeze = pretrained is not None and epoch < freeze_backbone_epochs
        for p in model.backbone.parameters():
            p.requires_grad = not freeze

        model.train()
        order = list(range(n_train))
        rng.shuffle(order)
        epoch_loss = 0.0
        epoch_batches = 0

        for i in range(0, n_train, batch_size):
            if max_steps is not None and steps_done >= max_steps:
                break
            idx = torch.tensor(order[i : i + batch_size], dtype=torch.long)
            batch = {k: v[idx].to(device) for k, v in train_data.items()}
            if mirror_aug and rng.random() < 0.5:
                u_m, ctx_m, sp_m = mirror_step_tensors(
                    batch["units"], batch["global_ctx"], batch["spatial_cands"]
                )
                batch["units"] = u_m
                batch["global_ctx"] = ctx_m
                batch["spatial_cands"] = sp_m

            opt.zero_grad(set_to_none=True)
            with amp_ctx():
                out = model(
                    batch["units"],
                    batch["global_ctx"],
                    batch["action_type"],
                    batch["target_is_board"],
                    batch["target_id"],
                    batch["spatial_cands"],
                )
                loss, metrics = compute_policy_value_loss(out, batch)

            if scaler.is_enabled():
                scaler.scale(loss).backward()
                scaler.unscale_(opt)
                nn.utils.clip_grad_norm_(model.parameters(), 1.0)
                scaler.step(opt)
                scaler.update()
            else:
                loss.backward()
                nn.utils.clip_grad_norm_(model.parameters(), 1.0)
                opt.step()

            epoch_loss += metrics["total"]
            epoch_batches += 1
            last_metrics = metrics
            steps_done += 1

        avg_loss = epoch_loss / max(1, epoch_batches)
        if avg_loss < best_loss:
            best_loss = avg_loss
            best_state = copy.deepcopy(model.state_dict())

        if ckpt_path:
            torch.save(
                {
                    "vocab_size": vocab_size,
                    "catalog_size": catalog_size,
                    "width": width,
                    "dropout": dropout,
                    "epoch": epoch + 1,
                    "best_loss": best_loss,
                    "model": model.state_dict(),
                    "best_state": best_state,
                    "optimizer": opt.state_dict(),
                    "scaler": scaler.state_dict() if scaler.is_enabled() else None,
                },
                ckpt_path,
            )
        if max_steps is not None and steps_done >= max_steps:
            break

    model.load_state_dict(best_state)
    if best_path:
        torch.save(
            {
                "vocab_size": vocab_size,
                "catalog_size": catalog_size,
                "width": width,
                "dropout": dropout,
                "state_dict": best_state,
            },
            best_path,
        )

    return {
        "amp_dtype": amp_dtype,
        "steps_done": steps_done,
        "best_loss": best_loss,
        "last_metrics": last_metrics,
    }


def make_synthetic_policy_pack(n_steps: int = 32, vocab_size: int = 16, catalog_size: int = 32):
    """Create a small synthetic pre-packed policy dataset for local smoke tests."""
    torch.manual_seed(42)
    t_len = 6
    k_cands = 8
    units = torch.zeros(n_steps, t_len, SCALE_WIDTH)
    units[:, :, 0] = torch.randint(1, vocab_size, (n_steps, t_len)).float()
    units[:, :, 1] = torch.randint(0, 2, (n_steps, t_len)).float()
    units[:, :, 2] = torch.randn(n_steps, t_len) * 100.0
    units[:, :, 3] = torch.randn(n_steps, t_len) * 80.0
    units[:, :, 8] = 1000.0
    units[:, :, 9] = 500.0
    units[:, :, 10] = 2.0
    units[:, :, 11] = 200.0

    action_type = torch.randint(0, NUM_ACTION_TYPES, (n_steps,))
    legal_action_types = torch.ones(n_steps, NUM_ACTION_TYPES, dtype=torch.bool)
    target_is_board = torch.tensor(
        [ACTION_TYPES[int(a)] in BOARD_TARGET_ACTIONS for a in action_type],
        dtype=torch.bool,
    )
    target_id = torch.where(
        target_is_board,
        torch.randint(0, t_len, (n_steps,)),
        torch.randint(0, catalog_size, (n_steps,)),
    )
    legal_board_targets = torch.ones(n_steps, t_len, dtype=torch.bool)
    legal_catalog_targets = torch.ones(n_steps, catalog_size, dtype=torch.bool)
    spatial_cands = torch.randn(n_steps, k_cands, 3) * 100.0
    spatial_cands[..., 2] = torch.randint(0, 2, (n_steps, k_cands)).float()
    spatial_target = torch.randint(0, k_cands, (n_steps,))
    legal_spatial = torch.ones(n_steps, k_cands, dtype=torch.bool)

    return {
        "vocab_size": vocab_size,
        "catalog_size": catalog_size,
        "train": {
            "units": units,
            "global_ctx": torch.randn(n_steps, GLOBAL_CTX_DIM),
            "action_type": action_type,
            "legal_action_types": legal_action_types,
            "target_is_board": target_is_board,
            "target_id": target_id,
            "legal_board_targets": legal_board_targets,
            "legal_catalog_targets": legal_catalog_targets,
            "spatial_cands": spatial_cands,
            "spatial_target": spatial_target,
            "legal_spatial": legal_spatial,
            "mask_type": torch.ones(n_steps, dtype=torch.bool),
            "mask_target": action_type != ACTION_TYPE_TO_ID["end_turn"],
            "mask_spatial": torch.tensor(
                [ACTION_TYPES[int(a)] in SPATIAL_ACTIONS for a in action_type],
                dtype=torch.bool,
            ),
            "mask_value": torch.ones(n_steps, dtype=torch.bool),
            "round_win": torch.randint(0, 2, (n_steps,)).float(),
            "match_win": torch.randint(0, 2, (n_steps,)).float(),
        },
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pack-in", type=Path, help="Pre-packed policy .pt archive")
    parser.add_argument("--backbone-ckpt", type=Path, help="Pretrained v3 checkpoint from 5a")
    parser.add_argument("--epochs", type=int, default=5)
    parser.add_argument("--batch-size", type=int, default=64)
    parser.add_argument("--lr", type=float, default=1e-3)
    parser.add_argument("--width", type=int, default=64)
    parser.add_argument(
        "--device", default="cuda" if torch.cuda.is_available() else "cpu"
    )
    parser.add_argument("--save-dir", type=Path)
    parser.add_argument("--resume", action="store_true")
    parser.add_argument("--smoke", action="store_true")
    parser.add_argument("--max-steps", type=int)
    args = parser.parse_args()

    if args.smoke:
        args.epochs = min(args.epochs, 2)
        args.max_steps = args.max_steps or 6
        packed = make_synthetic_policy_pack(n_steps=32)
    else:
        if not args.pack_in or not args.pack_in.exists():
            raise FileNotFoundError("--pack-in is required unless --smoke is set")
        packed = torch.load(args.pack_in, map_location="cpu", weights_only=False)

    res = train_policy(
        packed,
        backbone_ckpt=args.backbone_ckpt,
        epochs=args.epochs,
        batch_size=args.batch_size,
        lr=args.lr,
        width=args.width,
        device=args.device,
        save_dir=args.save_dir,
        resume=args.resume,
        max_steps=args.max_steps,
    )
    print(json.dumps(res, indent=2, allow_nan=False))


if __name__ == "__main__":
    main()

"""Time one planner turn the way the brain makes it: the system prompt and one
screenshot, streamed. The screenshot is a made-up desktop, never the real
screen, so this can run anywhere.

    .venv/bin/python scripts/bench_planner.py --model chatgpt:gpt-6.1-terra --task "open Brave" --runs 3

Without --model it uses the provider in ~/.freefall/brain.toml (the app's).
Keys come from the environment (clients/linux examples/with_key passes the
keyring's key without printing it).
"""

from __future__ import annotations

import argparse
import asyncio
import io
import os
import time

from PIL import Image, ImageDraw

from freefall.brain.prompt import build_context, system_prompt
from freefall.config import load_config
from freefall.providers import get_provider
from freefall.providers.base import Message
from freefall.types import Frame


def fake_desktop(w: int = 1280, h: int = 720) -> bytes:
    im = Image.new("RGB", (w, h), (236, 239, 244))
    d = ImageDraw.Draw(im)
    d.rectangle([0, h - 44, w, h], fill=(32, 36, 44))  # taskbar
    for i, name in enumerate(["Files", "Brave", "Terminal", "Telegram", "Settings"]):
        x = 20 + i * 60
        d.rectangle([x, h - 38, x + 40, h - 6], fill=(70 + i * 30, 90, 160))
        d.text((x, h - 62), name, fill=(20, 20, 20))
    d.rectangle([200, 80, 1080, 600], fill=(255, 255, 255), outline=(180, 180, 180))
    d.text((220, 95), "Documents - File Manager", fill=(10, 10, 10))
    for r in range(8):
        d.text((230, 140 + r * 40), f"report_{r}.pdf", fill=(40, 40, 40))
    buf = io.BytesIO()
    im.save(buf, "JPEG", quality=70)
    return buf.getvalue()


async def main(args: argparse.Namespace) -> None:
    cfg = load_config(os.path.expanduser(args.config))
    if args.model:
        cfg.provider = args.model
    if args.effort:
        cfg.codex_effort = args.effort
    provider = get_provider(cfg.provider, cfg)
    frame = Frame(jpeg=fake_desktop(), width=1280, height=720, t=0.0)
    context = build_context(
        task=args.task, frame=frame, turn=1, max_turns=40, held="none", confirmed=[], feedback=[]
    )
    prompt = system_prompt("pixels", platform="linux", can_open=True)
    try:
        for i in range(args.runs):
            t0 = time.perf_counter()
            first = None
            text = ""
            async for piece in provider.stream(
                [Message("system", prompt), Message("user", context)], images=[frame], max_tokens=200
            ):
                if piece and first is None:
                    first = time.perf_counter() - t0
                text += piece or ""
            total = time.perf_counter() - t0
            print(
                f"{cfg.provider} run {i + 1}: first text {first or total:.2f}s, whole {total:.2f}s -> "
                f"{text.strip()[:100]!r}",
                flush=True,
            )
    finally:
        from freefall.providers import chatgpt

        await chatgpt.close_all()


if __name__ == "__main__":
    p = argparse.ArgumentParser()
    p.add_argument("--model", default="")
    p.add_argument("--task", default="open Brave")
    p.add_argument("--runs", type=int, default=3)
    p.add_argument("--effort", default="", help="Codex reasoning effort for chatgpt: models (low, medium...)")
    p.add_argument("--config", default="~/.freefall/brain.toml")
    asyncio.run(main(p.parse_args()))

"""Image Generation module: text-to-image via HTTP (TinyTrope / Stable Diffusion).

Sends a prompt to a configurable text-to-image API base URL and supports
iterative prompt refinement driven by voice feedback (e.g. "make it brighter"
-> add a brightness modifier).

If the remote API is unreachable, returns a clearly-marked demo image URL
instead of crashing (graceful degradation).
"""

from __future__ import annotations

import logging
from typing import Optional

import httpx

from app.core.config import settings

logger = logging.getLogger("uncle_roger.image_gen")

# Feedback -> prompt modifier mappings for voice-driven refinement.
FEEDBACK_MODIFIERS = {
    "brighter": "bright, high brightness, vivid lighting",
    "bright": "bright, high brightness, vivid lighting",
    "darker": "dark, low brightness, moody lighting",
    "dark": "dark, low brightness, moody lighting",
    "blue background": "blue background",
    "red background": "red background",
    "green background": "green background",
    "black background": "black background",
    "white background": "white background",
    "blurry": "blurry, soft focus",
    "sharp": "sharp, high detail, crisp",
    "colorful": "colorful, vibrant colors",
    "black and white": "black and white, grayscale",
    "larger": "large scale, expansive",
    "smaller": "small scale, intimate",
}

_client: Optional[httpx.Client] = None


def _get_client() -> httpx.Client:
    global _client
    if _client is None:
        _client = httpx.Client(timeout=settings.IMAGE_TIMEOUT)
    return _client


def _adjust_prompt(prompt: str, feedback: str) -> str:
    """Adjust a generation prompt based on voice feedback text."""
    feedback_lower = feedback.lower()
    additions = []
    for key, modifier in FEEDBACK_MODIFIERS.items():
        if key in feedback_lower and modifier not in prompt:
            additions.append(modifier)
    if additions:
        prompt = prompt.rstrip().rstrip(".")
        prompt += ", " + ", ".join(additions)
    # Always echo the feedback as guidance so the refinement is traceable.
    prompt += f". Patient feedback: {feedback}."
    return prompt


def generate_image(prompt: str) -> dict:
    """Generate an image from a text prompt.

    Returns an envelope: {"ok": bool, "data": {"image_url": str, "prompt": str,
    "demo": bool}, "error": str|None}.
    """
    try:
        client = _get_client()
        headers = {"Authorization": f"Bearer {settings.IMAGE_API_KEY}"}
        response = client.post(
            f"{settings.IMAGE_API_BASE_URL}/text-to-image",
            json={"prompt": prompt},
            headers=headers,
        )
        response.raise_for_status()
        payload = response.json()
        image_url = payload.get("image_url") or payload.get("url") or str(payload)
        return {
            "ok": True,
            "data": {
                "image_url": image_url,
                "prompt": prompt,
                "demo": False,
            },
            "error": None,
        }
    except Exception as exc:  # graceful degradation
        logger.warning("Image API unavailable (%s); returning demo image", exc)
        demo_url = "demo://generated-image?prompt=" + prompt.replace(" ", "%20")
        return {
            "ok": True,
            "data": {
                "image_url": demo_url,
                "prompt": prompt,
                "demo": True,
            },
            "error": None,
            "note": f"text-to-image API unavailable: {exc}",
        }


def refine_image(prompt: str, feedback: str, satisfied: Optional[bool] = None) -> dict:
    """Refine an image based on patient voice feedback.

    If ``satisfied`` is True the gate passes and no new image is generated.
    Otherwise the prompt is adjusted and a new image is generated (the loop
    back to Image Generation in the n8n workflow).

    Returns an envelope with ``data.satisfied`` indicating whether the loop
    should continue.
    """
    if satisfied is True:
        return {
            "ok": True,
            "data": {
                "satisfied": True,
                "prompt": prompt,
                "image_url": None,
            },
            "error": None,
        }

    adjusted_prompt = _adjust_prompt(prompt, feedback)
    result = generate_image(adjusted_prompt)
    result["data"]["satisfied"] = False
    return result


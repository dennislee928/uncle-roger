"""AES-256 encryption helpers for sensitive patient data.

Uses AES-256-GCM (via ``cryptography``) for authenticated encryption. The key
is a base64-encoded 32-byte value taken from ``settings.ENCRYPTION_KEY``. If no
key is configured one is generated at runtime and a warning is logged - this is
fine for local demo use but a stable key *must* be provided for production so
encrypted data remains decryptable across restarts.
"""

from __future__ import annotations

import base64
import logging
import os
from typing import Optional

from cryptography.hazmat.primitives.ciphers.aead import AESGCM

from app.core.config import settings

logger = logging.getLogger("uncle_roger.security")

_KEY: Optional[bytes] = None
_AESGCM: Optional[AESGCM] = None


def _get_aesgcm() -> AESGCM:
    global _KEY, _AESGCM
    if _AESGCM is not None:
        return _AESGCM

    raw = settings.ENCRYPTION_KEY
    if raw:
        try:
            _KEY = base64.b64decode(raw)
        except Exception as exc:  # pragma: no cover - defensive
            logger.warning("Invalid ENCRYPTION_KEY (%s); generating a new key", exc)
            raw = ""
    if not raw:
        _KEY = AESGCM.generate_key(bit_length=256)
        logger.warning(
            "ENCRYPTION_KEY not set; generated a random AES-256 key at runtime. "
            "Encrypted data will NOT be decryptable after restart. "
            "Set ENCRYPTION_KEY=<base64 32-byte key> in .env for production."
        )

    _AESGCM = AESGCM(_KEY)  # type: ignore[arg-type]
    return _AESGCM


def encrypt(plaintext: Optional[str]) -> Optional[str]:
    """Encrypt a string with AES-256-GCM. Returns a base64 ciphertext or None."""
    if plaintext is None:
        return None
    aesgcm = _get_aesgcm()
    nonce = os.urandom(12)  # 96-bit nonce as recommended for GCM
    ciphertext = aesgcm.encrypt(nonce, plaintext.encode("utf-8"), None)
    return base64.b64encode(nonce + ciphertext).decode("ascii")


def decrypt(ciphertext: Optional[str]) -> Optional[str]:
    """Decrypt a base64 AES-256-GCM ciphertext. Returns the plaintext or None."""
    if ciphertext is None:
        return None
    aesgcm = _get_aesgcm()
    data = base64.b64decode(ciphertext)
    nonce, body = data[:12], data[12:]
    return aesgcm.decrypt(nonce, body, None).decode("utf-8")


def generate_key() -> str:
    """Generate a new base64-encoded AES-256 key suitable for ENCRYPTION_KEY."""
    return base64.b64encode(AESGCM.generate_key(bit_length=256)).decode("ascii")

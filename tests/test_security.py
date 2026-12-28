"""Tests for AES-256 encryption helpers."""

from app.core.security import encrypt, decrypt, generate_key


def test_encrypt_decrypt_roundtrip():
    plaintext = "sensitive patient transcript"
    ciphertext = encrypt(plaintext)
    assert ciphertext != plaintext
    assert decrypt(ciphertext) == plaintext


def test_encrypt_none_returns_none():
    assert encrypt(None) is None
    assert decrypt(None) is None


def test_ciphertext_is_nondeterministic():
    # AES-256-GCM uses a random nonce, so identical plaintexts differ.
    assert encrypt("hello") != encrypt("hello")


def test_generate_key_length():
    import base64

    key = generate_key()
    decoded = base64.b64decode(key)
    assert len(decoded) == 32  # AES-256 key


def test_decrypt_tampered_raises():
    import pytest

    ciphertext = encrypt("hello")
    tampered = ciphertext[:-1] + ("A" if ciphertext[-1] != "A" else "B")
    with pytest.raises(Exception):
        decrypt(tampered)

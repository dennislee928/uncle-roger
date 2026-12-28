"""Tests for the image generation / refinement service."""

from app.services import image_gen as image_service


def test_generate_image_demo_when_api_unavailable(monkeypatch):
    # Force the HTTP client to raise so the demo fallback is exercised.
    class FakeResponse:
        def raise_for_status(self):
            raise RuntimeError("connection refused")

    class FakeClient:
        def post(self, *args, **kwargs):
            raise RuntimeError("connection refused")

    monkeypatch.setattr(image_service, "_get_client", lambda: FakeClient())

    result = image_service.generate_image("a calm blue sky")

    assert result["ok"] is True
    assert result["data"]["image_url"].startswith("demo://")
    assert result["data"]["prompt"] == "a calm blue sky"
    assert result["data"]["demo"] is True
    assert "note" in result


def test_adjust_prompt_adds_modifiers():
    prompt = "a calm sky"
    adjusted = image_service._adjust_prompt(prompt, "make it brighter")
    assert "bright" in adjusted.lower()
    assert "Patient feedback: make it brighter." in adjusted


def test_adjust_prompt_preserves_existing_modifiers():
    prompt = "bright, high brightness, vivid lighting sky"
    adjusted = image_service._adjust_prompt(prompt, "make it brighter")
    assert adjusted.count("bright, high brightness, vivid lighting") == 1


def test_refine_satisfied_true_skips_generation():
    result = image_service.refine_image("a calm sky", "it is perfect", satisfied=True)
    assert result["ok"] is True
    assert result["data"]["satisfied"] is True


def test_refine_not_satisfied_regenerates(monkeypatch):
    monkeypatch.setattr(image_service, "_get_client", lambda: (_ for _ in ()).throw(RuntimeError("down")))
    result = image_service.refine_image("a calm sky", "make it brighter", satisfied=False)
    assert result["ok"] is True
    assert result["data"]["satisfied"] is False
    assert result["data"]["image_url"].startswith("demo://")

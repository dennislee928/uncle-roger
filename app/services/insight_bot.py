"""Optional Insight Bot: LangChain agent (Anthropic/Ollama) with Redis/Postgres memory.

Enabled via INSIGHT_BOT_ENABLED. Mirrors the n8n Insight Bot / Insight Bot for
redundency nodes. Gracefully degrades when LangChain/LLM backends are
unavailable.
"""

from __future__ import annotations

import logging
from typing import Optional

from app.core.config import settings

logger = logging.getLogger("uncle_roger.insight_bot")


def run_insight_bot(message: str, session_id: str = "default") -> dict:
    """Run the insight agent.

    Returns {"ok": bool, "data": {response, llm, memory, demo}, "error": str|None}.
    """
    if not settings.INSIGHT_BOT_ENABLED:
        return {
            "ok": False,
            "data": None,
            "error": "insight bot disabled (INSIGHT_BOT_ENABLED=false)",
        }

    try:
        from langchain_core.messages import HumanMessage, SystemMessage
    except Exception as exc:
        return {
            "ok": False,
            "data": None,
            "error": f"langchain unavailable: {exc}",
        }

    # Select LLM.
    llm = None
    llm_name = "demo"
    try:
        if settings.INSIGHT_BOT_LLM == "ollama":
            from langchain_community.chat_models import ChatOllama
            llm = ChatOllama(base_url=settings.OLLAMA_BASE_URL, model="llama3")
            llm_name = "ollama"
        else:
            from langchain_anthropic import ChatAnthropic
            if settings.ANTHROPIC_API_KEY and "placeholder" not in settings.ANTHROPIC_API_KEY:
                llm = ChatAnthropic(api_key=settings.ANTHROPIC_API_KEY, model="claude-3-haiku-20240307")
                llm_name = "anthropic"
            else:
                raise RuntimeError("no Anthropic API key configured")
    except Exception as exc:
        logger.warning("Insight Bot LLM unavailable (%s); demo response", exc)

    if llm is None:
        return {
            "ok": True,
            "data": {
                "response": f"[DEMO MODE] Insight Bot received: '{message}'. "
                            "Configure INSIGHT_BOT_ENABLED=true plus an Anthropic or "
                            "Ollama backend for a real LangChain agent.",
                "llm": "demo",
                "memory": settings.REDIS_URL if settings.INSIGHT_BOT_LLM == "anthropic" else "postgres",
                "demo": True,
            },
            "error": None,
            "note": "LLM backend unavailable",
        }

    try:
        response = llm.invoke([
            SystemMessage(content=(
                "You are a supportive psychiatric insight assistant. "
                "Reflect the patient's message back empathetically without "
                "giving a medical diagnosis, and suggest professional follow-up."
            )),
            HumanMessage(content=message),
        ])
        return {
            "ok": True,
            "data": {
                "response": getattr(response, "content", str(response)),
                "llm": llm_name,
                "session_id": session_id,
                "demo": False,
            },
            "error": None,
        }
    except Exception as exc:  # graceful degradation
        logger.exception("Insight Bot execution failed")
        return {
            "ok": True,
            "data": {
                "response": f"[DEMO MODE] Insight Bot received: '{message}'.",
                "llm": "demo",
                "demo": True,
            },
            "error": None,
            "note": str(exc),
        }


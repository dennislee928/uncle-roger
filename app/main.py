"""Uncle Roger FastAPI application factory.

Mounts the workflow routers and initializes the database on startup.
"""

from __future__ import annotations

import logging
from contextlib import asynccontextmanager

from fastapi import FastAPI
from fastapi.responses import JSONResponse

from app.core.config import settings
from app.db.session import init_db
from app.routers import audio, image, analysis, summary

logger = logging.getLogger("uncle_roger")


@asynccontextmanager
async def lifespan(app: FastAPI):
    # Configure structured (JSON) logging.
    logging.basicConfig(
        level=getattr(logging, settings.LOG_LEVEL.upper(), logging.INFO),
        format="%(asctime)s %(levelname)s %(name)s %(message)s",
    )
    # Initialize database tables (idempotent).
    init_db()
    logger.info("Uncle Roger backend initialized (DATABASE_URL=%s)",
                settings.DATABASE_URL)
    yield
    logger.info("Uncle Roger backend shutting down")


def create_app() -> FastAPI:
    app = FastAPI(
        title=settings.APP_NAME,
        description=(
            "Local Action Model for Psychiatric Patient Interaction. "
            "Implements the n8n workflow topology as a Python call graph: "
            "voice input (Wav2Vec2 + spaCy) -> image generation/refinement "
            "(TinyTrope/Stable Diffusion) -> multimodal classification "
            "(XGBoost/SVM, optional Qiskit) -> personalized summary (OpenAI) "
            "-> encrypted storage (SQLite/PostgreSQL)."
        ),
        version="1.0.0",
        lifespan=lifespan,
    )

    app.include_router(audio.router)
    app.include_router(image.router)
    app.include_router(analysis.router)
    app.include_router(summary.router)

    @app.get("/", tags=["health"])
    def root():
        return {
            "ok": True,
            "data": {
                "name": settings.APP_NAME,
                "version": "1.0.0",
                "endpoints": [
                    "POST /audio-input",
                    "POST /image/generate",
                    "POST /image/refine",
                    "POST /analysis",
                    "POST /summary",
                    "GET /health",
                ],
                "consent_gates": {
                    "PATIENT_CONSENT_1": settings.PATIENT_CONSENT_1,
                    "PATIENT_CONSENT_2": settings.PATIENT_CONSENT_2,
                    "PATIENT_CONSENT_3": settings.PATIENT_CONSENT_3,
                },
                "quantum_enabled": settings.QUANTUM_ENABLED,
                "insight_bot_enabled": settings.INSIGHT_BOT_ENABLED,
            },
            "error": None,
        }

    @app.get("/health", tags=["health"])
    def health():
        return {
            "ok": True,
            "data": {"status": "healthy"},
            "error": None,
        }

    return app


app = create_app()

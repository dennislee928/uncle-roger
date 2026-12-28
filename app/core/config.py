"""Application configuration via Pydantic Settings.

All settings are read from environment variables (or a ``.env`` file if present).
No real secrets are committed - see ``.env.example`` for the template.
"""

from functools import lru_cache

from pydantic_settings import BaseSettings, SettingsConfigDict


class Settings(BaseSettings):
    """Runtime configuration.

    Consent gates (PATIENT_CONSENT_*) implement the "If patient agreed" x3
    branches from the n8n workflow. Each is a configurable boolean flag.
    """

    model_config = SettingsConfigDict(
        env_file=".env",
        env_file_encoding="utf-8",
        env_prefix="",
        extra="ignore",
    )

    # ------------------------------------------------------------------ app
    APP_NAME: str = "Uncle Roger - Local Action Model"
    DEBUG: bool = False
    LOG_LEVEL: str = "INFO"

    # ---------------------------------------------------------------- server
    HOST: str = "0.0.0.0"
    PORT: int = 8000

    # ------------------------------------------------------------- voice/STT
    STT_MODEL: str = "facebook/wav2vec2-large-960h"
    STT_DEVICE: str = "cpu"  # cpu | cuda | mps
    STT_SAMPLING_RATE: int = 16000

    # ---------------------------------------------------------------- NLP
    SPACY_MODEL: str = "en_core_web_sm"

    # --------------------------------------------------- image generation
    # Configurable text-to-image base URL (TinyTrope / Stable Diffusion API).
    IMAGE_API_BASE_URL: str = "http://127.0.0.1:7860"
    IMAGE_API_KEY: str = "placeholder-tinytrope-api-key"
    IMAGE_TIMEOUT: int = 60

    # ----------------------------------------------------- data classification
    CLASSIFIER_MODEL: str = "xgboost"  # xgboost | svm | rule
    CLASSIFIER_FALLBACK: str = "rule"  # fallback when the primary model fails

    # ------------------------------------------------------- summary (OpenAI)
    OPENAI_API_KEY: str = "placeholder-openai-api-key"
    OPENAI_MODEL: str = "gpt-4o-mini"

    # ---------------------------------------------------------- storage/sec
    # Defaults to a local SQLite database. Set DATABASE_URL to a PostgreSQL
    # connection string to use PostgreSQL instead.
    DATABASE_URL: str = "sqlite:///./uncle_roger.db"
    # Base64-encoded 32-byte AES-256 key. Generated at runtime if left empty.
    ENCRYPTION_KEY: str = ""

    # ------------------------------------------------------- consent gates
    PATIENT_CONSENT_1: bool = False  # voice input / STT
    PATIENT_CONSENT_2: bool = False  # data analysis / classification
    PATIENT_CONSENT_3: bool = False  # summary generation & storage

    # ----------------------------------------------------------- quantum
    QUANTUM_ENABLED: bool = False
    QUANTUM_BACKEND: str = "simulator"  # simulator | ibm_cloud
    QUANTUM_API_URL: str = "https://lab.ibm.com"
    # The n8n workflow waits 5 hours; we simulate with a much shorter value.
    QUANTUM_WAIT_SECONDS: int = 5

    # ---------------------------------------------------------- insight bot
    INSIGHT_BOT_ENABLED: bool = False
    INSIGHT_BOT_LLM: str = "anthropic"  # anthropic | ollama
    ANTHROPIC_API_KEY: str = "placeholder-anthropic-api-key"
    OLLAMA_BASE_URL: str = "http://localhost:11434"
    REDIS_URL: str = "redis://localhost:6379/0"


@lru_cache
def get_settings() -> Settings:
    """Cached settings singleton."""
    return Settings()


# Module-level convenience instance (imported by the rest of the app).
settings = get_settings()

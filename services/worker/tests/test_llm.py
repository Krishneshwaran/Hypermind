"""LLM providers (llm.py) with mocked HTTP, the /internal/llm endpoints, and reel frame descriptions."""

import json
from pathlib import Path

import httpx
import pytest
from fastapi.testclient import TestClient

from hypermind_worker import create_app, llm

KEY = "test-internal-key"
ENV = {"OPENAI_API_KEY": "sk-o", "ANTHROPIC_API_KEY": "sk-a", "GEMINI_API_KEY": "g-k", "OLLAMA_URL": "http://ollama:11434/"}


@pytest.fixture
def env(monkeypatch):
    for k, v in ENV.items():
        monkeypatch.setenv(k, v)
    monkeypatch.delenv("OPENAI_BASE_URL", raising=False)


def mock(handler):
    seen: list[httpx.Request] = []

    def wrap(req: httpx.Request):
        seen.append(req)
        return handler(req)

    return httpx.Client(transport=httpx.MockTransport(wrap)), seen


IMG = llm.Image(b"\x89PNG", "image/png")


def test_openai_responses_request_and_text(env):
    c, seen = mock(lambda r: httpx.Response(200, json={"output": [
        {"type": "reasoning", "summary": []},
        {"type": "message", "content": [{"type": "output_text", "text": " Answer [1] "}]}]}))
    assert llm.generate("openai", "gpt-x", "sys", "q", [IMG], client=c) == "Answer [1]"
    req = seen[0]
    body = json.loads(req.content)
    assert str(req.url) == "https://api.openai.com/v1/responses"
    assert req.headers["authorization"] == "Bearer sk-o"
    assert body["instructions"] == "sys" and body["store"] is False and body["max_output_tokens"] == 4000
    content = body["input"][0]["content"]
    assert content[0] == {"type": "input_text", "text": "q"}
    assert content[1]["type"] == "input_image" and content[1]["image_url"].startswith("data:image/png;base64,")


def test_anthropic_messages_request(env):
    c, seen = mock(lambda r: httpx.Response(200, json={"content": [{"type": "text", "text": "hi"}]}))
    assert llm.generate("anthropic", "claude-x", "sys", "q", [IMG], client=c) == "hi"
    req = seen[0]
    body = json.loads(req.content)
    assert req.headers["x-api-key"] == "sk-a" and req.headers["anthropic-version"] == llm.ANTHROPIC_VERSION
    assert body["system"] == "sys" and "temperature" not in body
    assert body["messages"][0]["content"][0]["source"] == {"type": "base64", "media_type": "image/png", "data": IMG.b64()}


def test_gemini_request_skips_thought_parts(env):
    c, seen = mock(lambda r: httpx.Response(200, json={"candidates": [{"content": {"parts": [
        {"text": "thinking", "thought": True}, {"text": "done"}]}}]}))
    assert llm.generate("gemini", "gemini-x", "sys", "q", [IMG], client=c) == "done"
    req = seen[0]
    body = json.loads(req.content)
    assert req.url.path == "/v1beta/models/gemini-x:generateContent" and req.headers["x-goog-api-key"] == "g-k"
    assert body["systemInstruction"] == {"parts": [{"text": "sys"}]}
    assert body["contents"][0]["parts"][1] == {"inlineData": {"mimeType": "image/png", "data": IMG.b64()}}


def test_ollama_chat_request(env):
    c, seen = mock(lambda r: httpx.Response(200, json={"message": {"role": "assistant", "content": "ok"}}))
    assert llm.generate("ollama", "llava:7b", "sys", "q", [IMG], client=c) == "ok"
    body = json.loads(seen[0].content)
    assert str(seen[0].url) == "http://ollama:11434/api/chat" and body["stream"] is False
    assert body["messages"][0] == {"role": "system", "content": "sys"} and body["messages"][1]["images"] == [IMG.b64()]


def test_model_lists(env):
    routes = {
        "/v1/models": {"data": [{"id": "gpt-5"}, {"id": "text-embedding-3-small"}, {"id": "claude-z", "display_name": "Claude Z"}]},
        "/v1beta/models": {"models": [
            {"name": "models/gemini-a", "displayName": "Gemini A", "supportedGenerationMethods": ["generateContent"]},
            {"name": "models/embed", "supportedGenerationMethods": ["embedContent"]}]},
        "/api/tags": {"models": [{"name": "llama3.2:latest"}]},
    }
    c, _ = mock(lambda r: httpx.Response(200, json=routes[r.url.path]))
    assert [m["id"] for m in llm.list_models("openai", c)] == ["gpt-5", "claude-z"]
    assert llm.list_models("anthropic", c)[2] == {"id": "claude-z", "label": "Claude Z"}
    assert llm.list_models("gemini", c) == [{"id": "gemini-a", "label": "Gemini A"}]
    assert llm.list_models("ollama", c) == [{"id": "llama3.2:latest", "label": "llama3.2:latest"}]


def test_errors_are_user_safe(env):
    c, _ = mock(lambda r: httpx.Response(401, text="invalid key sk-o..."))
    with pytest.raises(llm.LlmError) as e:
        llm.generate("openai", "m", "s", "q", client=c)
    assert "rejected" in str(e.value) and "sk-o" not in str(e.value)
    c, _ = mock(lambda r: httpx.Response(200, json={"output": []}))
    with pytest.raises(llm.LlmError, match="empty"):
        llm.generate("openai", "m", "s", "q", client=c)


def test_unconfigured_and_invalid(monkeypatch):
    monkeypatch.delenv("ANTHROPIC_API_KEY", raising=False)
    with pytest.raises(llm.LlmError) as e:
        llm.generate("anthropic", "m", "s", "q")
    assert e.value.not_configured and "ANTHROPIC_API_KEY" in str(e.value)
    with pytest.raises(ValueError):
        llm.generate("cohere", "m", "s", "q")
    with pytest.raises(ValueError):
        llm.generate("gemini", "../x?y", "s", "q")


class NoEmbedder:
    models: dict = {}


@pytest.fixture
def client(env):
    with TestClient(create_app(KEY, NoEmbedder)) as c:
        yield c


def test_internal_llm_endpoints(client, monkeypatch):
    monkeypatch.delenv("GEMINI_API_KEY")
    h = {"X-Internal-Key": KEY}
    assert client.get("/internal/llm/providers").status_code == 401
    providers = client.get("/internal/llm/providers", headers=h).json()["providers"]
    assert {p["id"]: p["configured"] for p in providers} == {"openai": True, "anthropic": True, "gemini": False, "ollama": True}
    monkeypatch.setattr(llm, "generate", lambda *a, **k: "answer")
    body = {"provider": "openai", "model": "gpt-x", "system": "s", "prompt": "p"}
    assert client.post("/internal/llm/generate", json=body, headers=h).json() == {"text": "answer"}
    assert client.post("/internal/llm/generate", json={**body, "provider": "x"}, headers=h).status_code == 422
    res = client.get("/internal/llm/providers/gemini/models", headers=h)
    assert res.status_code == 503 and res.json()["detail"]["code"] == "llm_unavailable"
    assert client.get("/internal/llm/providers/nope/models", headers=h).status_code == 400

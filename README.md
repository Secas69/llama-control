# Llama Control

**A native Windows app for running local LLMs with llama.cpp, with memory planning, automatic model switching and one
endpoint for all your models.** Written in Rust (egui). No browser UI.

[Deutsche Fassung](README.de.md) · [Download](https://github.com/viktoschi/llama-control/releases/latest) · [MIT license](LICENSE)

![Model view with memory plan](docs/models.png)

> The user interface is currently in German.

## What it does

- **Tells you whether a model fits before you start it.** Reads the GGUF header and shows how weights, experts, KV cache,
  vision part and buffers will fill GPU and RAM. After each start it measures the real values and plans with those next time.
- **Loads the right model on demand.** Programs talk to one OpenAI-compatible endpoint. If they ask for a model that is not
  loaded, Llama Control switches to it. Running answers are finished first.
- **Frees your GPU when you are done.** Unused models are unloaded after a time you choose (30 minutes by default). A switch
  turns automatic loading off, for example when other programs need the GPU.
- **Runs search models next to the chat model.** Embedding and reranking models are found automatically, run on the CPU and start
  with the first request to `/v1/embeddings` or `/v1/rerank`, so the GPU stays free for the language model.
- **Combines local and cloud models.** It manages a local [LiteLLM](https://github.com/BerriAI/litellm) proxy, so tools such as
  OpenCode see local models, cloud providers and image models in one list. Everything is set up with forms, not config files.
- **Shows what you use.** Requests and tokens per day and model. Only numbers are stored, never your conversations.
- **Starter models.** No model yet? Download MiniCPM5 1B (0.7 GB) or 2B (1.6 GB) with one click.
- **Optional agent mode in the chat.** The model can read and write files in one working folder. Leaving it or running commands
  needs a second, explicit checkbox. Off by default, and the chat asks before each call.
- **Optional images in the chat.** Ask your text model for a picture; ComfyUI paints it and it shows up in the chat.
- **Optional web search in the chat.** One switch adds Exa search to the browser chat, no account or setup needed. Off by default,
  because search queries leave your PC.
- **Generates images** through ComfyUI. The language model is unloaded first and ComfyUI is started when needed.
- **Installs and updates llama.cpp, LiteLLM and ComfyUI** with one click.
- **Can be controlled by AI agents** through a built-in MCP server.

![Usage per day and model](docs/usage.png)

<sub>Both screenshots show example data.</sub>

## Requirements

- Windows 10 or 11
- An NVIDIA GPU (memory planning reads NVML; updates fetch the CUDA build of llama.cpp)
- Disk space: about 1 GB for llama.cpp, 1 GB for LiteLLM, 14 GB for ComfyUI, plus your models

## Getting started

1. Download the zip from the [latest release](https://github.com/viktoschi/llama-control/releases/latest) and unpack it into
   its own folder. Everything the app installs goes below this folder unless you choose another one.
2. Start `LlamaControl.exe`. Windows may warn about an unknown publisher, because the exe is not signed. A SHA-256 file is
   included with every release.
3. Follow the setup:

| Step | What happens |
|---|---|
| llama.cpp | Downloads the build that fits your GPU driver, including the CUDA runtime (Vulkan without an NVIDIA GPU) |
| Models | Put GGUF files into the `modelle` folder or pick your own, then search. Image and embedding files are skipped |
| LiteLLM, optional | Installs the recommended version with its own Python. Nothing needs to be installed beforehand |
| ComfyUI, optional | Downloads the portable build for NVIDIA cards, or uses one you already have |

Startup options for ComfyUI, including a separate folder for all image models, are in the **Startoptionen** tab. Every GitHub download is checked against its SHA-256 checksum. Each step also accepts an existing installation.

New to local models? Info icons explain every setting in plain language with a recommendation, and each tab has a short
introduction. The **?** button in the header turns this help off and on. Once a model is running, **Im Browser chatten** opens
the chat page that comes with llama.cpp.

Closing the window keeps the app running in the notification area. Right-click the icon to quit.

### Updates

The app looks for new versions of llama.cpp, LiteLLM and ComfyUI at startup and once a day. It installs only when you click.
LiteLLM versions are recommended after 7 days on PyPI. After each LiteLLM update the venv is checked for unknown `.pth` files,
the way the compromised releases of March 2026 spread. If one is found, LiteLLM stays off.

## Endpoints

All servers listen on `127.0.0.1` only.

| Port | Purpose |
|---|---|
| 4000 | LiteLLM: all local, cloud and image models |
| 8098 | Gateway: OpenAI-compatible, loads the requested local model (`/v1/models`, `/v1/chat/completions`, `/v1/images/generations`) |
| 8099 | Control API: `/status`, `/modelle`, `/start`, `/wechsel` (switch), `/stopp`, `/neustart`, `/auto_laden` |
| 8080 | llama-server itself (port set per profile) |

```
your tool ─► LiteLLM :4000 ─┬─► cloud providers
                            └─► gateway :8098 ─┬─► llama-server (loads the model)
                                               └─► ComfyUI (images)
```

### MCP server

```
claude mcp add --scope user llama-control -- "C:\path\to\LlamaControl.exe" --mcp
```

Tools cover status, models, memory plan, profiles, start, switch, stop, logs and a test prompt.

## Privacy

- Everything runs on your PC. The app connects to the internet only to check GitHub and PyPI for updates, to download what you install,
  and to reach the cloud providers you add.
- API keys stay in `litellm\.env` or in your Windows user variables.
- The usage file contains model names and counts, no text.

## Building

```
bauen.cmd          release build, copies the exe next to the sources
bauen.cmd debug
cargo test
```

The code and its comments are in German. [README.de.md](README.de.md) describes the modules and the design rules.
Every push to `main` builds and tests on GitHub Actions and publishes a new release.

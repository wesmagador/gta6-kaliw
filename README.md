<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/splash.svg">
    <img src="assets/logo-light.svg" alt="GTAKaliw" width="460">
  </picture>
</p>

<h1 align="center">GTAKaliw</h1>

<p align="center">
  <strong>The Kaliw supremacy</strong>
</p>

<p align="center">
  Windows x64 · Direct3D 12 · NVIDIA (RTX DLSS / FG / Reflex) &amp; AMD (FSR / XeSS) · Otimizado para 8 GB de VRAM &amp; 60 FPS
</p>

---

## Edições / Branches

- **`main` (atual)**: **GTAKaliw Windows + NVIDIA/AMD Edition** — runner e compilador de shaders próprio com motor nativo Direct3D 12, identidade visual **Azul Meia-Noite (Midnight Blue)**, otimizações dedicadas para **placas de 8 GB de VRAM (ex.: RTX 4060)**, alvo padrão de **60 FPS** e executável independente **`target\release\gtakaliw.exe`** (pronto para runner personalizável no **AmericasLauncher**).
- **`linux`**: **GTAKaliw Linux Edition** — edição anterior baseada em PengVIn (Vulkan/RADV para Linux).

## Otimizações incluídas na edição Windows + NVIDIA

- **Teto automático de 7 GB de VRAM (`LARP_VRAM_6GB_CAP`, ativo por padrão)**
  - Placas da classe ≤ 8,5 GiB recebem teto de processo em **7.168 MiB (7 GiB)** com margem proativa de **4%** (alvo de 6.881 MiB) para compactação e liberação de caches *antes* de o DXGI jogar dados na RAM do sistema (override para placas físicas de 6 GB: `LARP_VRAM_CAP_MB=6144`; desligar: `LARP_VRAM_6GB_CAP=0`).
  - Pool automático de streaming reduzido para **36% da VRAM disponível (máximo 2.304 MiB)** em placas ≤ 8,5 GiB, deixando ampla folga de VRAM e RAM para **DLSS**, **Frame Generation** e **Ray Tracing**.
  - **Copy slabs** mantêm folga reduzida (`32 MiB`) e varredura ociosa rápida (`5 s`). O gate estrito (`LARP_COPY_SLAB_BUDGET=1`) fica *opt-in* para evitar *spill* excessivo via PCIe em Series X.
  - Cache de mips mantidos (`kept_mips`) limitado a **64–128 MiB** em placas ≤ 8 GiB (override via `LARP_KEPT_MIPS_MB`).
  - **Modo PSO enxuto (`LARP_PSO_LEAN`, ativo automaticamente em ≤ 8,5 GiB)**: carrega no início apenas pipelines realmente desenhados (teto padrão `LARP_PSO_LEAN_MAX=4000`), reduzindo centenas de MB de VRAM do driver e RAM comprometida sem recusar nenhum desenho.
  - **Liberação proativa de heaps vazios de buffers da placa (`LARP_EMPTY_HEAP_RELEASE_S=5`)**: devolve heaps ociosos em segundo plano (1 s ao atingir o alvo) com *backoff* exponencial se forem recriados logo em seguida.
  - **LRU quente/frio + lista fantasma para mips (`LARP_TEX_KEEP_HOT`, ativo por padrão)**: descarta texturas usadas uma única vez antes das reutilizadas (0 MB extra de VRAM, menos *pop-in* e menos releituras).
- **Menor uso de RAM (meta ≤ 8 GB)**
  - Pool morno do pager (`WARM_CAP_NORMAL`) reduzido para **96 MiB** (`32 MiB` sob pressão; override via `LARP_ARENA_KEEP`).
  - Heaps de *upload / readback / shared* na RAM limitados a **64 MiB** com **3** reservas máximas (`4 s` ociosas, mantendo apenas 1 reserva quente).
  - Cache de descompressão DirectStorage/zlib reduzido para **32 / 128 MiB** conforme RAM do sistema (8 / 12+ GB; override via `LARP_INFLATE_CACHE_MB`).
  - Botão de 1 clique **"Preset 6 GB VRAM / 8 GB RAM"** no **`GTAKaliw-Setup.cmd`** para configurar tudo de uma vez.
- **Envio adiantado (`LARP_SUBMIT_AHEAD`, ligado com 12+ threads)**: o preparo dos comandos sai da thread do jogo. Ligado por padrão a exemplo do VIctory Bogdy 3 (GPL-3.0); `LARP_SUBMIT_AHEAD=0` desliga.
- **60 FPS + Fidelidade Gráfica + NVIDIA RTX**
  - `settings.ini` gerado com **`resolution = 1920x1080`**, **`frame_rate = 60`** e **`reflex = default` (`On`)** por padrão (com opção **`Boost`** no menu F10 que trava os clocks da GPU no máximo durante trechos limitados pela CPU, usando marcadores `SIMULATION` / `RENDERSUBMIT` / `PRESENT`).
  - **Resolução editável** diretamente no **F10 → Display** (aplicada na próxima inicialização), em `settings.ini` ou no configurador pré-jogo **`GTAKaliw-Setup.cmd`** (`LARP_RESOLUTION` continua tendo prioridade quando definido por um launcher).
  - **Descoberta automática de DLSS + Streamline + Frame Generation**: mesmo sem variáveis de ambiente do launcher (runners personalizáveis), o `gtakaliw.exe` encontra automaticamente `dlss\`, `streamline\`, `fsr\`, `xess\`, `nvngx_latewarp.dll` e carrega `mfg\MFGUnlocker.dll` quando `3x`/`4x` estiver selecionado.
  - **`LARP_FRAME_CATCH_UP` ativo por padrão** para recuperar ticks perdidos em esperas curtas e manter ritmo estável.
  - **Fidelidade gráfica v0.8.1**: correções de reflexos em espelhos e **NVIDIA Wave32** (`LARP_PINGPONG_EXCHANGE=0`), sombras solares e de cabelo, postes distantes (cube arrays), HDR com RCAS/CAS/NIS e *split lighting* paralelo por padrão — nível visual equiparado à edição PengVIn.
  - **DLSS** selecionado automaticamente em GPUs NVIDIA (com fallback para FSR/XeSS em AMD/Intel).
  - Suporte completo a **DLSS-G / Multi-Frame Generation (2x–4x)**, **NVIDIA Ray Reconstruction**, **Reflex**, **FSR 4** e **XeSS**.
  - **210 shaders de substituição** compilados com `dxc.exe` (`-O3`), **Fat LTO** e alocador **mimalloc v3**.
  - Frame pacing preciso com margem spin-wait de 1,5 ms para manter 60 FPS estáveis sem micro-travamentos de timer do Windows.
- **Identidade GTAKaliw (Azul Meia-Noite)**
  - Título de janela, overlay **F9** / **F10** com emblema geométrico **K** e tema **Azul Meia-Noite (`KALIW`, `#1d4ed8` / `#070b16`)**, executável próprio **`gtakaliw.exe`**, mensagens de erro/CLI, ícones (`assets/` e `launcher/`) e compilador de shaders próprio.

## Como compilar no Windows

Requisitos:
- Windows 10/11 x64
- [Rustup](https://rustup.rs) (toolchain MSVC)
- Visual Studio 2022 Build Tools (**Desktop development with C++** + Windows 10/11 SDK com `dxc.exe`)

No *x64 Native Tools Command Prompt for VS 2022*:

```bat
set "DXC=C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\dxc.exe"
set "RUSTFLAGS=-C target-cpu=x86-64-v3"
cargo build --release --locked -p larp
```

O executável é gerado em `target\release\gtakaliw.exe` junto com os shaders compilados em `target\release\shader-replace\`. No **AmericasLauncher**, aponte o runner personalizável diretamente para `target\release\gtakaliw.exe`.

Durante o build `release` no Windows, o próprio `build.rs` baixa e verifica automaticamente (via SHA-256) as bibliotecas de runtime necessárias em `target\release\` ao lado de `gtakaliw.exe`: **`D3D12` (Agility SDK 1.620.2)**, **`SDL3`**, **`DLSS`**, **`DLSSRR`**, **`DLSSLATEWARP` (Reflex 2 Frame Warp)**, **`Streamline`**, **`MFG-Unlocker`**, **`FSR`** e **`XeSS`**. Para pular essa etapa (ex.: build offline), defina `GTAKALIW_SKIP_RUNTIMES=1`. Também é copiado o configurador pré-jogo **`GTAKaliw-Setup.cmd`** (tema Azul Meia-Noite) para escolher resolução, Frame Gen, Reflex e instalar/atualizar cada runtime ou aplicar o `NV-Profile` antes de iniciar o jogo. Se preferir baixar manualmente via terminal:

```powershell
.\scripts\get-runtimes.ps1 -Destination target\release
```

## Preset padrão (6 GB VRAM / 8 GB RAM)

Por padrão, o `settings.ini` gerado em novas instalações já vem pronto com o preset econômico (editável ao vivo no **F10** ou em `GTAKaliw-Setup.cmd`):
- `resolution = 1920x1080`
- `upscaler = default` (automático: DLSS em NVIDIA, FSR em AMD)
- `upscaler_mode = balanced`
- `texture_detail = 1 level down`
- `draw_scale = 80%` (cai sozinho até 50% quando o jogo não segura 30 FPS e volta quando há folga; `LARP_AUTO_DRAW_DISTANCE=0` desliga)
- `crowd_density = 75%`
- `traffic_density = 75%`
- `frame_generation = default` (desligado; mude para `2x` se tiver sobra de VRAM/Hz)
- `reflex = default` (`On`; use `boost` se quiser travar o clock máximo da GPU)
- `frame_rate = 60`

## Créditos e Licença

Mantido sob a identidade **GTAKaliw** (`wesmagador`), licenciado sob **GPL-3.0-or-later** (`LICENSE`).
Baseado em código aberto sob GPL-3.0-or-later (Vodka `skuza-oss/vodka`, larp, PengVIn, VIctory Bogdy Engine V2.7.0 `rad:zAcnoYcDAjaT2pVwiEwrtdHZ2DRk` e contribuidores da comunidade).

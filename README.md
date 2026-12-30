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

- **`main` (atual)**: **GTAKaliw Windows + NVIDIA/AMD Edition** — runner e compilador de shaders próprio com motor nativo Direct3D 12, identidade visual **Azul Meia-Noite (Midnight Blue)**, otimizações dedicadas para **placas de 8 GB de VRAM (ex.: RTX 4060)**, alvo padrão de **60 FPS** e executável independente **`target\release\GTA6.exe`** (pronto para runner personalizável no **AmericasLauncher**).
- **`linux`**: **GTAKaliw Linux Edition** — edição anterior baseada em PengVIn (Vulkan/RADV para Linux).

## Otimizações incluídas na edição Windows + NVIDIA

- **Teto automático de 7 GB de VRAM (`GTA6_VRAM_6GB_CAP`, ativo por padrão)**
  - Placas da classe ≤ 8,5 GiB recebem teto de processo em **7.168 MiB (7 GiB)** com margem proativa de **4%** (alvo de 6.881 MiB) para compactação e liberação de caches *antes* de o DXGI jogar dados na RAM do sistema (override para placas físicas de 6 GB: `GTA6_VRAM_CAP_MB=6144`; desligar: `GTA6_VRAM_6GB_CAP=0`).
  - Pool automático de streaming reduzido para **36% da VRAM disponível (máximo 2.304 MiB)** em placas ≤ 8,5 GiB, deixando ampla folga de VRAM e RAM para **DLSS**, **Frame Generation** e **Ray Tracing**.
  - **Copy slabs** mantêm folga reduzida (`32 MiB`) e varredura ociosa rápida (`5 s`). O gate estrito (`GTA6_COPY_SLAB_BUDGET=1`) fica *opt-in* para evitar *spill* excessivo via PCIe em Series X.
  - Cache de mips mantidos (`kept_mips`) limitado a **64–128 MiB** em placas ≤ 8 GiB (override via `GTA6_KEPT_MIPS_MB`).
  - **Modo PSO enxuto (`GTA6_PSO_LEAN`, ativo automaticamente em ≤ 8,5 GiB)**: carrega no início apenas pipelines realmente desenhados (teto padrão `GTA6_PSO_LEAN_MAX=4000`), reduzindo centenas de MB de VRAM do driver e RAM comprometida sem recusar nenhum desenho.
  - **Liberação proativa de heaps vazios de buffers da placa (`GTA6_EMPTY_HEAP_RELEASE_S=5`)**: devolve heaps ociosos em segundo plano (1 s ao atingir o alvo) com *backoff* exponencial se forem recriados logo em seguida.
  - **LRU quente/frio + lista fantasma para mips (`GTA6_TEX_KEEP_HOT`, ativo por padrão)**: descarta texturas usadas uma única vez antes das reutilizadas (0 MB extra de VRAM, menos *pop-in* e menos releituras).
- **Menor uso de RAM (meta ≤ 8 GB)**
  - Pool morno do pager (`WARM_CAP_NORMAL`) reduzido para **96 MiB** (`32 MiB` sob pressão; override via `GTA6_ARENA_KEEP`).
  - Heaps de *upload / readback / shared* na RAM limitados a **64 MiB** com **3** reservas máximas (`4 s` ociosas, mantendo apenas 1 reserva quente).
  - Cache de descompressão DirectStorage/zlib reduzido para **32 / 128 MiB** conforme RAM do sistema (8 / 12+ GB; override via `GTA6_INFLATE_CACHE_MB`).
  - Botão de 1 clique **"Preset 6 GB VRAM / 8 GB RAM"** no **`GTAKaliw-Setup.cmd`** para configurar tudo de uma vez.
- **Envio adiantado (`GTA6_SUBMIT_AHEAD`, ligado com 12+ threads)**: a espera pela tradução das listas e o preparo dos comandos saem da thread do jogo (`GTA6_SUBMIT_AHEAD_TRANSLATE=0` devolve só a espera). Ligado por padrão a exemplo do VIctory Bogdy 3 (GPL-3.0); `GTA6_SUBMIT_AHEAD=0` desliga.
- **60 FPS + Fidelidade Gráfica + NVIDIA RTX**
  - `settings.ini` gerado com **`resolution = 1920x1080`**, **`frame_rate = 60`** e **`reflex = default` (`On`)** por padrão (com opção **`Boost`** no menu F10 que trava os clocks da GPU no máximo durante trechos limitados pela CPU, usando marcadores `SIMULATION` / `RENDERSUBMIT` / `PRESENT`).
  - **Resolução editável** diretamente no **F10 → Display** (aplicada na próxima inicialização), em `settings.ini` ou no configurador pré-jogo **`GTAKaliw-Setup.cmd`** (`GTA6_RESOLUTION` continua tendo prioridade quando definido por um launcher).
  - **Descoberta automática de DLSS + Streamline + Frame Generation**: mesmo sem variáveis de ambiente do launcher (runners personalizáveis), o `GTA6.exe` encontra automaticamente `dlss\`, `streamline\`, `fsr\`, `xess\`, `nvngx_latewarp.dll` e carrega `mfg\MFGUnlocker.dll` em todo início numa RTX 40 (assim `3x` a `6x` valem na hora) e, nas outras placas NVIDIA, quando `3x` a `6x` estiver selecionado.
  - **`GTA6_FRAME_CATCH_UP` ativo por padrão** para recuperar ticks perdidos em esperas curtas e manter ritmo estável.
  - **Fidelidade gráfica v0.8.1**: correções de reflexos em espelhos e **NVIDIA Wave32** (`GTA6_PINGPONG_EXCHANGE=0`), sombras solares e de cabelo, postes distantes (cube arrays), HDR com RCAS/CAS/NIS e *split lighting* paralelo por padrão — nível visual equiparado à edição PengVIn.
  - **DLSS** selecionado automaticamente em GPUs NVIDIA (com fallback para FSR/XeSS em AMD/Intel).
  - Suporte completo a **DLSS-G / Multi-Frame Generation (2x–6x em RTX 40 e 50)**, **NVIDIA Ray Reconstruction**, **Reflex**, **FSR 4** e **XeSS**.
  - **210 shaders de substituição** compilados com `dxc.exe` (`-O3`), **LTO** (thin, para compilar mais rápido) e alocador **mimalloc v3**.
  - Frame pacing preciso com margem spin-wait de 1,5 ms para manter 60 FPS estáveis sem micro-travamentos de timer do Windows.
- **Identidade GTAKaliw (Azul Meia-Noite)**
  - Título de janela, overlay **F9** / **F10** com emblema geométrico **K** e tema **Azul Meia-Noite (`KALIW`, `#1d4ed8` / `#070b16`)**, executável próprio **`GTA6.exe`**, mensagens de erro/CLI, ícones (`assets/` e `launcher/`) e compilador de shaders próprio.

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

O executável é gerado em `target\release\GTA6.exe` junto com os shaders compilados em `target\release\shader-replace\`. No **AmericasLauncher**, aponte o runner personalizável diretamente para `target\release\GTA6.exe`.

Durante o build `release` no Windows, o próprio `build.rs` baixa e verifica automaticamente (via SHA-256) as bibliotecas de runtime necessárias em `target\release\` ao lado de `GTA6.exe`: **`D3D12` (Agility SDK 1.620.2)**, **`SDL3`**, **`DLSS`**, **`DLSSRR`**, **`DLSSLATEWARP` (Reflex 2 Frame Warp)**, **`Streamline`**, **`MFG-Unlocker`**, **`FSR`**, **`XeSS`** e o **`VI:MP` 0.3.9** (em `vimp\`). Para pular essa etapa (ex.: build offline), defina `GTAKALIW_SKIP_RUNTIMES=1`. Também é copiado o configurador pré-jogo **`GTAKaliw-Setup.cmd`** (tema Azul Meia-Noite) para escolher resolução, Frame Gen, Reflex e instalar/atualizar cada runtime ou aplicar o `NV-Profile` antes de iniciar o jogo. Se preferir baixar manualmente via terminal:

```powershell
.\scripts\get-runtimes.ps1 -Destination target\release
```

O build também compila o **renderizador nativo de PC** e coloca os programas dele em `target\release\native\`. Isso aumenta bastante o tempo do primeiro build. Para pular, defina `GTAKALIW_SKIP_NATIVE=1`; se essa parte falhar, o resto do Kaliw compila normalmente e o cargo mostra um aviso.

O perfil de compilação rápida (`thin` LTO, 16 unidades) fica em `.cargo/config.toml`. Para o perfil antigo, mais lento de compilar, defina `CARGO_PROFILE_RELEASE_LTO=fat` e `CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1`.

## Opções de início (aba INÍCIO das Configurações Avançadas)

Todas passam a valer ao reiniciar o jogo. No padrão, vale o que o launcher mandar; o que você escolher no menu tem prioridade sobre o launcher.

| Opção | `settings.ini` |
| --- | --- |
| Ray tracing por hardware | `ray_tracing` |
| Fila de compute assíncrona | `async_compute` |
| Ultrawide | `ultrawide` |
| VSync | `vsync` |
| Permitir tearing | `allow_tearing` |
| Pular introdução | `skip_intro` |
| Status no Steam | `steam_status` |
| Correção do clima | `weather_fix` |
| Corrigir carregamento das ruas | `fix_road_loading` |
| Orçamento de streaming (MB) | `stream_budget` |

### Renderizador nativo

Vem do [VODKA Continued](https://git.gtahub.st/ClemEsBot1/vodka-continued) (Hustler, de CoinTosser e contribuidores; veja [`native/NOTICE.md`](native/NOTICE.md) e [`native/KALIW.md`](native/KALIW.md)).

- Testado no Windows 11 24H2. Do Windows 10 2004 em diante ele tenta, e uma janela diz o que faltar. Em placas Radeon o jogo não abre, porque a placa pode parar de responder (`GTA6_NATIVE_RADEON=1` libera para teste).
- Na primeira vez prepara os shaders a partir do seu próprio jogo, com uma janela de progresso. Se algo falhar antes de o jogo abrir, uma janela diz o motivo.
- Carrega os mesmos mods, das mesmas pastas. Mods que dependem da imagem carregada pelo renderizador antigo podem não funcionar.
- Usa o mesmo `settings.ini` e os mesmos saves, copiados antes para `saves-before-native` (as 5 cópias mais novas ficam).
- Tem DLSS, FSR, HDR10 e ultrawide (`resolution`, `ultrawide = on` e o `uw-options.ini`), e o menu de pausa dele traz **Configurações Avançadas**, **Mods**, **Online** e **Sair do jogo**.
- O `vicerpf_mods` não é carregado como DLL nele: o próprio leitor de arquivos abre os arquivos da pasta do mod.
- Ainda não tem Ray Reconstruction, XeSS nem a geração de quadros da AMD. O renderizador antigo, que traduz as chamadas do console, não é mais usado em nenhum início, e a opção `native_renderer` não existe mais.

## Pasta do jogo: mods, online e início sem launcher

- **Uma pasta só para os dois inícios:** saves e configurações ficam em `%LOCALAPPDATA%\gta6\data` e os shaders em `%LOCALAPPDATA%\gta6\cache`. No primeiro início, o que versões anteriores tinham em `%LOCALAPPDATA%\larp` é movido para lá, sem compilar os shaders de novo. Se havia saves nas duas pastas, continuam os jogados por último e os outros ficam em `gta6\saves-antigos`. A pasta `larp` some se não sobrar nada nela; arquivos que não são do jogo ficam. Isso acontece uma vez. Se você também usa outro programa que guarda os saves em `larp` (LarpCity, VODKA), faça uma cópia antes: ele não vai mais encontrar os dele ali. `GTA6_DATA_DIR` e `GTA6_CACHE_DIR` escolhem outras pastas.
- **Pelo launcher:** os mods vêm de `mods` ao lado do `GTA6.exe` compilado e de `%LOCALAPPDATA%\vodka\mods`. Se nenhuma das duas tiver mods, vale a pasta `Mods` do jogo, com o VISE dela. Cada início também mantém uma cópia pronta na pasta do jogo: tudo em `x64\`, como nas versões de PC da série. O pequeno `GTA6.exe` que versões anteriores deixavam ao lado do jogo é removido. A pasta `bin` de uma versão anterior vira `x64`. São cerca de 500 MB; `GTA6_GAME_COPY=0` desliga.
- **Pelo `x64\GTA6.exe` da pasta do jogo:** abre sem launcher, com as opções do último início pelo launcher. O registro fica em `x64\GTA6.log`.
  - **Mods:** só os da pasta `Mods` que fica dentro da pasta do jogo, com o VISE em `Mods\VISE`. O que for novo nas pastas do launcher é copiado para lá uma vez. Nada que já esteja em `Mods` é substituído, e o que você apagar não volta. Atualizações de um mod já copiado precisam ser copiadas à mão.
  - **Saves, configurações e shaders:** os mesmos do início pelo launcher.
- **Status no Steam:** o Steam mostra que você está jogando **Grand Theft Auto VI**, como jogo de fora da loja, em todo início (pelo launcher ou pela `x64`). Na primeira vez o jogo pergunta antes de se pôr na sua biblioteca do Steam, e o Steam fecha e abre de novo uma vez. O arquivo anterior fica guardado ao lado dele (`shortcuts.vdf.gta6-…`). A página do jogo na biblioteca recebe capa, fundo, imagem horizontal e logo, com a arte oficial baixada uma vez do site da Rockstar Games (cerca de 5 MB). Uma imagem que você já tenha escolhido não é trocada. Precisa da cópia em `x64`. Desligue em **Configurações Avançadas > Status no Steam** ou com `steam_status = off`.
- **Exit Game:** a opção de sair do próprio jogo, em **Pausa > Jogo**, funciona sem mod (`GTA6_EXIT_GAME=0` desliga). O `larp_exit_game.dll` não é mais copiado para `Mods`, e a cópia que já estava lá é removida. A do launcher fica onde está.
- **Tela inicial:** o jogo passa sozinho pela tela que pede um botão, sem o mod `larp_skip_player_inputs.dll` (`GTA6_SKIP_PLAYER_INPUTS=0` desliga). Porte do [mod de Geofferey](https://github.com/Geofferey/larp-skip-player-inputs).
- **Conquistas:** no renderizador nativo, o próprio jogo guarda as conquistas, avisa na tela e mostra tudo em **Configurações Avançadas > Conquistas**, com o que falta para os 100%. Continua o progresso do mod [Achievements, de SumoNoir](https://github.com/Sumo1433/SumoNoir-Achievements), que não é mais carregado (`GTA6_ACHIEVEMENTS=0` desliga). As imagens das conquistas são dos donos do jogo e não vêm junto.
- **Online:** o [VI:MP](https://github.com/VI-MP/VI-MP) faz parte do jogo. O cliente (`vimp\gta6-online.dll`) é compilado do código oficial com os [patches do Kaliw](https://github.com/wesmagador/gta6-mp/tree/claude/cliente-online) e só é carregado quando você entra em um servidor pela página **Online**. Entrar e sair não fecha o jogo: ele carrega um mundo novo para o servidor e, na volta, a história do último salvamento. O que é salvo em um servidor fica em `online-saves`, ao lado dos saves da história, e é refeito a cada entrada. Servidores com arquivos próprios (mapas e modelos) ainda reabrem o jogo; `KALIW_ONLINE_RESTART=1` faz isso em todos. Um `vimp.asi` na pasta de mods não é usado. Servidores que só aceitam o arquivo oficial do VI:MP podem recusar este cliente.
- **Opções por arquivo:** `gta6.env` ao lado do `GTA6.exe` compilado (ou em `x64`, na pasta do jogo, para o início sem launcher), uma opção `GTA6_NOME=valor` por linha. `kaliw.env` e os nomes antigos `LARP_` continuam valendo, porque mods, VI:MP e launchers os usam.

## Preset padrão (6 GB VRAM / 8 GB RAM)

Por padrão, o `settings.ini` gerado em novas instalações já vem pronto com o preset econômico (editável ao vivo no **F10** ou em `GTAKaliw-Setup.cmd`):
- `resolution = 1920x1080`
- `upscaler = default` (automático: DLSS em NVIDIA, FSR em AMD)
- `upscaler_mode = balanced`
- `texture_detail = 1 level down`
- `draw_scale = 80%`
- `crowd_density = 75%`
- `traffic_density = 75%`
- `frame_generation = default` (desligado; mude para `2x` se tiver sobra de VRAM/Hz)
- `reflex = boost` (mantém o clock da GPU no máximo; `on` se quiser gastar menos energia)
- `frame_rate = 60`

## Créditos e Licença

Mantido sob a identidade **GTAKaliw** (`wesmagador`), licenciado sob **GPL-3.0-or-later** (`LICENSE`).
Baseado em código aberto sob GPL-3.0-or-later (Vodka `skuza-oss/vodka`, larp, PengVIn, VIctory Bogdy Engine V2.7.0 `rad:zAcnoYcDAjaT2pVwiEwrtdHZ2DRk` e contribuidores da comunidade).

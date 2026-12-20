<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/splash.svg">
    <img src="assets/logo-light.svg" alt="GTAKaliw" width="460">
  </picture>
</p>

<h1 align="center">GTAKaliw</h1>

<p align="center">
  The Kaliw supremacy
</p>

## Note

Windows is not and will not be supported. Nvidia support will come later.


## Requirements

- Linux with an AVX2-capable CPU.
- AMD, RDNA 2, 3 or 4. Currently mostly optimized for RDNA4.
- Git, [Rustup](https://rustup.rs), a C compiler and glslang.
- Radicle (optional, only if fetching signed upstream updates).

## Install

Clone **GTAKaliw** from GitHub and build from source on Linux:

```sh
git clone https://github.com/wesmagador/gta6-kaliw.git GTAKaliw &&
  cd GTAKaliw &&
  cargo build --release --locked -p pengvin
```

To install the desktop entry and launch the GUI using the built binary:

```sh
./target/release/pengvin install --source .
```

If you use [Radicle](https://radicle.xyz) for signed upstream updates, you can also run `./install.sh`.

## Credits

Maintained under the **Kaliw** identity (`wesmagador`), built upon upstream **PengVIn** and **larp**.

- 2SHY
- AnitaNothahit
- Arisechikun
- Boobaloo
- Cadyx
- cbd
- cerealfordinner
- Class
- ClosetPie
- Communist Austin Ayers
- d@wgson
- Dazd
- deadkid14
- Dot
- ę
- eryk (larp)
- Exo
- FLOPPY
- Florens
- Freaknd
- Fufunatorious
- goldfishdev
- Hellbound
- HeroOfOlympus
- Hufflez
- igotinfected
- Keldix
- Kroete
- ligmaballs
- lobomfz
- LOCKhart
- luke was here :)
- Noranumi
- owlw
- P@bc
- post
- Raptorbk45
- Rollins
- sandhu-s
- Semog
- SenNerd
- Smimo
- tav5c
- umceko
- v.v
- Valak
- VC12
- volcie
- zocram

## Extra credits

my beautiful wife
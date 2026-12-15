# Third-party notices

## DSH Pet behavior configuration, throw/slingshot physics, and preview media

### 1. Code adaptation (MIT License)

The DSH action pools, categories, weights, movement parameters, reference width,
sleep state transitions, and ballistic throw / wall-bounce / slingshot / landing-squash
physics in `src/lib/petBehavior.ts`, `src/lib/petThrowPhysics.ts`, `src/windows/PetWindow.tsx`,
and their corresponding unit tests are adapted from **DSH Pet** by **PC2005-cloud**:

- Upstream repository: https://github.com/PC2005-cloud/dsh-pet
- Animation configuration: `dsh-pet/assets/config.jsonc`
- Physics & interaction modules: `dsh-pet/src/shared/physics/*`, `dsh-pet/src/client/pet/card/sleep-machine.ts`
- Code license: MIT License (reproduced below and bundled in release assets at `public/licenses/dsh-pet.txt`)

```text
MIT License

Copyright (c) 2026 PC2005-cloud

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

### 2. "大肥鱼" character & companion media (CC BY-NC-SA 4.0 — Separate Non-Commercial Asset Notice)

The documentation preview GIFs under `docs/screenshots/dsh-pet/`, the bundled collision reaction clips under `src-tauri/assets/pet-hit/dsh-*.webm`, and the optional `dsh-pet-whale` companion package downloadable from the external Pets catalog depict the community fan-derivative character **「大肥鱼」** (Whale Maid). They are **separate creative media works**, not program source code, and are **excluded from Snapshot's MIT commercial grant** (any commercial redistribution of Snapshot must remove these media assets first):

- Upstream animation project: https://github.com/PC2005-cloud/dsh-pet
- Character origin: Community derivative of DeepSeek "大肥鱼" (**not** an official DeepSeek mascot);
  original character **「溟月」** created by Bilibili [@上善无形](https://space.bilibili.com/4456176),
  DeepSeek maid-whale design created by Bilibili [@ZipZipPipe](https://space.bilibili.com/4168597)
- Character & media license: [CC BY-NC-SA 4.0](https://creativecommons.org/licenses/by-nc-sa/4.0/)
  (Attribution-NonCommercial-ShareAlike 4.0 International)
- Original license declaration: https://www.bilibili.com/opus/1247156596114456581
  ("大肥鱼是遵守 CC BY-NC-SA 4.0 协议的形象，不可以以任何形式商业化。")

## Unofficial fan-derivative & AI-generated companion preview disclaimer (非官方非商用二创免责声明)

Companion character previews in `docs/screenshots/` (such as `docs/screenshots/makima/`) and optional character packs hosted in the external [Pets catalog](https://github.com/Maxwilldoit/Pets) are **unofficial, non-commercial fan/AI-generated derivative works** provided solely for open-source desktop companion demonstration and personal study:

- All referenced third-party character names, likenesses, and related intellectual property belong exclusively to their respective copyright and trademark owners. This project is **not** affiliated with, sponsored by, or endorsed by any rightsholder, and these character assets are **excluded from the MIT commercial license** and must never be used for commercial purposes.
- **Takedown policy (权利人联系即删)**: If you are a copyright or trademark owner (or authorized representative) and object to the inclusion of any preview image or companion asset, open an issue on this repository and the relevant files will be removed promptly.

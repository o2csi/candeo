# Changelog

## [0.23.0](https://github.com/o2csi/candeo/compare/v0.22.1...v0.23.0) (2026-11-30)


### Features

* **assistants:** offer Codex and GitHub Copilot CLI ([1b00f14](https://github.com/o2csi/candeo/commit/1b00f14812b239352f4929d5316935f3019bbc14))
* compile effects in Rust instead of the window ([44f09d7](https://github.com/o2csi/candeo/commit/44f09d785fd76e5777e47693da7b7d1fa396e9cb))
* **compiler:** compile effect TypeScript with Oxc ([91b9696](https://github.com/o2csi/candeo/commit/91b969618f895d74da195a3ea2ae7118ae20fdf3))
* compose layers over a target's base in the engine ([546648b](https://github.com/o2csi/candeo/commit/546648be1fad2675f460fe4e966b282680e34693))
* keep presets in settings.json, with commands to change them ([f9074f9](https://github.com/o2csi/candeo/commit/f9074f91fcda80fe61e5312b69e62a2b2162afea))
* **mcp:** serve read-only tools over a pipe only the user opens ([eb791f5](https://github.com/o2csi/candeo/commit/eb791f54eb80f9caf79bdf092353993b720c5683))
* name key groups by scancode ([a77e00a](https://github.com/o2csi/candeo/commit/a77e00ac646f9006aaa3dbd17878822601baaffc))
* narrow a layout to a mask's lights, once per mask ([2dc87e6](https://github.com/o2csi/candeo/commit/2dc87e65ede2879f5e554b74dbea33abcc0f5013))
* **openrgb:** add an SDK client and launcher behind a feature ([2ea1489](https://github.com/o2csi/candeo/commit/2ea1489a3a4dfdb3186037c794bb78bb799677cd))
* **poc:** transpile effects with Oxc and compare them in the engine ([64f6e92](https://github.com/o2csi/candeo/commit/64f6e92cfb3689a4c1011f5ff79ece76b985876c))
* save and pick presets above an effect's settings ([d69d2f3](https://github.com/o2csi/candeo/commit/d69d2f35cd13a8fc4f43fb547cc964581da086de))
* **settings:** let assistants connect from Settings › Assistants ([49f5b52](https://github.com/o2csi/candeo/commit/49f5b52520dd4b4d5a704bed189b34b30414c5f4))
* **site:** self-host fonts, add sharing tags and a fuller landing page ([ca83199](https://github.com/o2csi/candeo/commit/ca8319915e48ec233fee659265f7701845c809e7))


### Bug Fixes

* **deps:** update cookie and url for security advisories ([51a4590](https://github.com/o2csi/candeo/commit/51a45904b8fd59655acced75036cd69656a249f9))
* keep a unit's serial fingerprint, not its serial, in the settings ([eace4ed](https://github.com/o2csi/candeo/commit/eace4ed8f6c238a02125b3d131d9c38a69cf113b))
* **mcp:** let the busy pipe state go unused on Unix ([7614ed3](https://github.com/o2csi/candeo/commit/7614ed31855d60bc9272919b53445d93fb3126b4))
* say when Controlled folder access refuses a write ([5c6ae59](https://github.com/o2csi/candeo/commit/5c6ae5919530a0b81e1238a2ff036624a351e002))


### Documentation

* compare Candeo with six RGB controllers, with sources ([93217a9](https://github.com/o2csi/candeo/commit/93217a998f2d77c5ee1f5f6735ce7c283c32b0cb))
* decide remote MCP over Streamable HTTP ([44092d5](https://github.com/o2csi/candeo/commit/44092d59c3d72c6ed840a4572ae251982d64e536))
* decide the layer card and saved layers and masks ([1a8cb6c](https://github.com/o2csi/candeo/commit/1a8cb6c7e638918625606b9114cdfdc83670c13d))
* decide the MCP server's transport, consent and tools ([9161441](https://github.com/o2csi/candeo/commit/916144151af13fb01f26cfcc12ac67fae0b520d9))
* decide the OpenRGB output, started as Hypercolor does ([7e2b3f7](https://github.com/o2csi/candeo/commit/7e2b3f77e43b1bee2fe885e55858c6c053f9de4a))
* describe effects compiled in Rust with Oxc ([4b27bdd](https://github.com/o2csi/candeo/commit/4b27bdd2a23e6e4d41d1434ca3206459926ed022))
* describe how Candeo meets Controlled folder access ([d8cee0b](https://github.com/o2csi/candeo/commit/d8cee0b4f665d37beb9aa9450589f3e4f7c49d7e))
* describe the OpenRGB output as decided ([c44adf1](https://github.com/o2csi/candeo/commit/c44adf18d92d30a06140baf045a91ad0ffc51e1e))
* design presets, named settings for one effect ([a6fac2c](https://github.com/o2csi/candeo/commit/a6fac2c1dfe126d7f2ded7c6f6ec4cad1fcf57b0))
* design the layers interface before step 2 ([4276812](https://github.com/o2csi/candeo/commit/4276812a9fc4a184b45f4a5a79db395855339274))
* document the MCP server and what it reads ([3dfb3d8](https://github.com/o2csi/candeo/commit/3dfb3d8462c2d901262f21da0c29bf4f00153d4b))
* link the MCP phases to their issues ([58a5777](https://github.com/o2csi/candeo/commit/58a577712f4804fbd0b062eba97f7ca3039c0ba8))
* mark key presses, games and sound as implemented ([565bb4d](https://github.com/o2csi/candeo/commit/565bb4db62c49d4ca47432b0978ce9a8a7bea286))
* mark the composition study decided ([4a0a639](https://github.com/o2csi/candeo/commit/4a0a6395255175d84a669791515cdb8e88d7cd81))
* name candeo-compiler in the layout ([5bfa215](https://github.com/o2csi/candeo/commit/5bfa215a9c03afe6b4db40eefc26a4b4b011fe35))
* name Codex and GitHub Copilot among the assistants ([c839e1b](https://github.com/o2csi/candeo/commit/c839e1b68cfab5ec8b56e06c40d65a972b030076))
* name the products each privacy and MCP observation covers ([cf50ca9](https://github.com/o2csi/candeo/commit/cf50ca9a225c6f7027fa17badb54992d45deb98d))
* point the OpenRGB design at its proof of concept ([f2d3fdb](https://github.com/o2csi/candeo/commit/f2d3fdb9ebd745025b7ca0ed1d9f747460815ae2))
* present assistants in the README, the listings and the site ([6626a72](https://github.com/o2csi/candeo/commit/6626a72b5c160ed1cc3e7d93fb0a839535a9ea37))
* presets in the Store listing, README, site and What's new ([1edae41](https://github.com/o2csi/candeo/commit/1edae418b61d1fc303436c17442e5c0f89b05edf))
* propose layers and overlay rules for composition ([8b65f74](https://github.com/o2csi/candeo/commit/8b65f74f3708c2857928ce864a3de0b4c244f046))
* rebuild the README as a tour with screenshots ([309e883](https://github.com/o2csi/candeo/commit/309e8831ef0ac8015b2058c65e012b7506360350))
* record what the headless transpilation PoC measured ([c43e7f8](https://github.com/o2csi/candeo/commit/c43e7f81792e62b6f9c64f298010b12eca1a51cc))
* say under what load the frame costs were measured ([98330f7](https://github.com/o2csi/candeo/commit/98330f76c43bfc10e8675f7b508a43265a7db919))
* study OpenRGB as an optional output ([5a3a516](https://github.com/o2csi/candeo/commit/5a3a516e6d26308925ff8ab7201ce9d3294aa76c))
* the MCP architecture note in English ([a8ad4d7](https://github.com/o2csi/candeo/commit/a8ad4d735fb85304563c0cc8aab00c7e998599c2))

## [0.22.1](https://github.com/o2csi/candeo/compare/v0.22.0...v0.22.1) (2026-11-05)


### Bug Fixes

* keep the settings a newer version wrote ([533ce3c](https://github.com/o2csi/candeo/commit/533ce3c34cf410da63f7a4c0a6863bad52e26067))


### Documentation

* refresh the Store listing, the site's counts and its gallery ([df115ed](https://github.com/o2csi/candeo/commit/df115eddb635bca646dbb788a7e68ea180fbdbc3))
* **site:** regions, devices not supported yet, and more to try ([f9ff3be](https://github.com/o2csi/candeo/commit/f9ff3be6b60ef2de6eea8662afd86dfdea3e71a3))


### CI/CD

* send the Store listing alone, and flag a stale one before release ([ef4e791](https://github.com/o2csi/candeo/commit/ef4e791583e50f28ffe68feb747fa8c2d31ba77a))
* send the Store listing and its screenshots through the API ([600c84f](https://github.com/o2csi/candeo/commit/600c84f98a15296c3fbbc201f3118a438f4bc257))
* write the winget manifests in version 1.28.0 ([3f355af](https://github.com/o2csi/candeo/commit/3f355af52bb02cee5d22588f11748e1b81061f40))

## [0.22.0](https://github.com/o2csi/candeo/compare/v0.21.0...v0.22.0) (2026-10-16)


### Features

* carry regions through the window's API and settings ([61e1a6b](https://github.com/o2csi/candeo/commit/61e1a6beb8bc871f64318e44e3bffa3c57b2e8b5))
* **devices:** fill in the machine's model when reporting a device ([60d450b](https://github.com/o2csi/candeo/commit/60d450b3c0dcc1bec473a753c6e758649c0ac5d3))
* **devices:** show and report devices not supported yet ([b78e2d1](https://github.com/o2csi/candeo/commit/b78e2d157df9f996b4ad76fa29b2bd61b4427317))
* keep split devices in settings ([21ac403](https://github.com/o2csi/candeo/commit/21ac4030c62f0b2eb036a9c4281380e5131b7ba0))
* lay a region's preview over its device's frames ([c7a8307](https://github.com/o2csi/candeo/commit/c7a8307e54efcd0e509c77ba0deae2253a1d41f9))
* let a device definition declare its regions ([2058077](https://github.com/o2csi/candeo/commit/2058077dd6439d80da18775488bb713f5da32fd2))
* light the Alienware 17 R5 ([bd6da18](https://github.com/o2csi/candeo/commit/bd6da184898a1bdb34b71ba7f3fe01bd0825e03e))
* list a region's bound settings under its signal ([765b42b](https://github.com/o2csi/candeo/commit/765b42b6d82ae12cf0226d00b3f915bdb2ed1642))
* match device definitions on the machine's model ([75680d5](https://github.com/o2csi/candeo/commit/75680d5847ee687966e8ce0cc01f48e5da752f53))
* match the m18 R1's zones on its machine ([561fde1](https://github.com/o2csi/candeo/commit/561fde1e251a34aeb81ef60d9a307fa2a5672aad))
* name a region in the effect commands ([3705079](https://github.com/o2csi/candeo/commit/370507914fd1636bd69fbb9d5f11330b0ec1ba8e))
* offer each region's effects in the tray ([f62cba7](https://github.com/o2csi/candeo/commit/f62cba7a9ecdf5473619c6496f3bd9f80a0a74b3))
* run an effect per region in Effects and the editor ([00ba5e7](https://github.com/o2csi/candeo/commit/00ba5e70de0598b5e8d51c4d21d77aa300bc3d9a))
* run one effect per region in a device's loop ([90d85c9](https://github.com/o2csi/candeo/commit/90d85c978a0e0d55cee4945a22b226486acae144))
* **site:** list the AW-ELC machines to verify ([f66cf24](https://github.com/o2csi/candeo/commit/f66cf2404f1b2bce4171367128fc28e1400012c5))
* split a device into regions in Devices ([9836d61](https://github.com/o2csi/candeo/commit/9836d615c97b495b303a60196ed48810c33528d6))
* unverified definitions for the AW-ELC machines ([79aaaf5](https://github.com/o2csi/candeo/commit/79aaaf5e08506497fcca69120db824dede08be22))


### Bug Fixes

* draw the 17 R5 keyboard zones 7, 6, 5 from left to right ([afc299d](https://github.com/o2csi/candeo/commit/afc299d7eb5f81bd2bf5edb37a61a9bdec7fe2f4))
* fit the follow switch in a region card ([c13a11d](https://github.com/o2csi/candeo/commit/c13a11d4556b3a9ed8edcef0304aec451423a680))
* hide the brightness slider where a device has none ([2fe338e](https://github.com/o2csi/candeo/commit/2fe338e9211373c0564aadecd800f575a47a717b))
* say the device where the window said the keyboard ([0f70f7a](https://github.com/o2csi/candeo/commit/0f70f7a997f1153bb27d321edd994b2439afb391))


### Refactoring

* say the device, not the keyboard, in Rust's text ([fe651c8](https://github.com/o2csi/candeo/commit/fe651c89cc56568935a518d5956793fa2d8c7bc6))


### Documentation

* design regions, one effect per part of a device ([5c17572](https://github.com/o2csi/candeo/commit/5c17572991d049dabbd30acb543f6f8356e5ede2))
* Devices shows lighting devices no definition describes ([f98b74a](https://github.com/o2csi/candeo/commit/f98b74ae37ffd2b430944c9a66e8b44fd31f7566))
* explain match.machine in the devices guide ([abf01bf](https://github.com/o2csi/candeo/commit/abf01bfc9afc50d0598251571161bb65ece66cff))
* install Candeo on Windows from the package the Store signs ([b2c5e3c](https://github.com/o2csi/candeo/commit/b2c5e3c536757f90e44657a58b4109d5a01c2da4))
* let a device definition name the machine it is for ([8fd8c0b](https://github.com/o2csi/candeo/commit/8fd8c0b2f9cb82a63c4b590c21dbf122c3c38985))
* mark the regions note implemented ([1664b1c](https://github.com/o2csi/candeo/commit/1664b1c24e459a7b32b95575866befe83cd48d26))
* no brightness slider without a brightness command ([388d82f](https://github.com/o2csi/candeo/commit/388d82ff28dffa0ab48198999669ceb1e70bf5e6))
* run the device generators' tests before pushing ([fc74e65](https://github.com/o2csi/candeo/commit/fc74e65b9a4144dee29f04754b5504154acc6cb3))
* the AW-ELC machines, unverified, from alienfx-tools' maps ([a7beff2](https://github.com/o2csi/candeo/commit/a7beff2521cf8bb84223a3b7acf93419b49b57d0))
* the m18 R1's zones are matched on its machine ([dc186d3](https://github.com/o2csi/candeo/commit/dc186d3d380c06fc7ce7a724568fc76d12f77a09))
* the privacy policy says what Report fills in ([6401b82](https://github.com/o2csi/candeo/commit/6401b828974057aa1a64178a0b72a5da7fb53258))


### CI/CD

* attach the Store package and send it to winget unattended ([1409fbe](https://github.com/o2csi/candeo/commit/1409fbe2eafe9686e162bb6f0d18233eefe83d7a))
* run the store watch daily and log only changes ([deddd91](https://github.com/o2csi/candeo/commit/deddd916024c2b9e83782a28a9ecf2e3a3af3504))
* run the tests of the unverified definitions' generators ([dcd4813](https://github.com/o2csi/candeo/commit/dcd48136c8ded2569f78025f7fc4d5778abe4ec5))
* Windows ships the package the Store signs ([e2d39da](https://github.com/o2csi/candeo/commit/e2d39da6f39d3898281cb8fbefe16acc2639205f))

## [0.21.0](https://github.com/o2csi/candeo/compare/v0.20.0...v0.21.0) (2026-09-29)


### Features

* **devices:** All lists the models an unverified definition describes ([372f2a4](https://github.com/o2csi/candeo/commit/372f2a4b98f9b2699ede029c12f0ef250ba5aea2))
* **devices:** try an unverified definition, and report how it lights ([6ced501](https://github.com/o2csi/candeo/commit/6ced501667fa4431eb8da8730bf65450de299461))
* **site:** answer whether a definition lights in one click ([74fc2cf](https://github.com/o2csi/candeo/commit/74fc2cf5550953cd0b0389d9f87d52c7bc68ac2e))


### Documentation

* the application leads to the unverified definitions ([eea59d0](https://github.com/o2csi/candeo/commit/eea59d04d94016b03c415d3aa7754d77964b17b1))
* the What's new line mentions All ([a2a9c66](https://github.com/o2csi/candeo/commit/a2a9c662337e39b47f72e7f979ce614d7dcef0e3))

## [0.20.0](https://github.com/o2csi/candeo/compare/v0.19.0...v0.20.0) (2026-09-29)


### Features

* **effects:** a Temperature effect, from cool to hot ([32f903d](https://github.com/o2csi/candeo/commit/32f903d87f4483a55d536d858f3970f3937b1a1f))
* **effects:** the gallery marks an effect following the computer ([cb244c9](https://github.com/o2csi/candeo/commit/cb244c9181b0088fbdd511fd2142b06c0e338ef3))
* **settings:** settings and brightness follow the computer ([6cb8962](https://github.com/o2csi/candeo/commit/6cb896260f318112c2d54bc394ff2abeae27113c))
* **system:** read what the computer is doing, for effects and settings ([a1f73aa](https://github.com/o2csi/candeo/commit/a1f73aa7610f9f7abe5bc6a38a83459cf0959c1c))


### Documentation

* the computer's activity, read without a driver ([812c55e](https://github.com/o2csi/candeo/commit/812c55edbfc86202748431e8c05381575e7ce813))
* the privacy policy says what is read of the computer ([87cd529](https://github.com/o2csi/candeo/commit/87cd5299a90ebe68b562fa2bebe2923015985ce0))

## [0.19.0](https://github.com/o2csi/candeo/compare/v0.18.0...v0.19.0) (2026-09-28)


### Features

* **devices:** one list, and Control or Release on each device ([ab4b9d3](https://github.com/o2csi/candeo/commit/ab4b9d3601874a1bcd94c61b5064e346917cb3dc))
* **effects:** the pickers of Automations and Games offer what applies ([d45bf9b](https://github.com/o2csi/candeo/commit/d45bf9b572359720f3fd09bfe240e66df776f8f8))


### Documentation

* quit an installed Candeo before the first tauri dev ([1dc034b](https://github.com/o2csi/candeo/commit/1dc034bfe737543373b1bcf243d042a2a98f9b79))

## [0.18.0](https://github.com/o2csi/candeo/compare/v0.17.0...v0.18.0) (2026-09-27)


### Features

* **devices:** a layout says whether its lights form a grid ([8dc4d3f](https://github.com/o2csi/candeo/commit/8dc4d3ff97cc145b819019972dc8549a87981eb7))
* **effects:** a Dota 2 effect ([4fcd451](https://github.com/o2csi/candeo/commit/4fcd45194cfc2f5e6aff7657b6a43ef952d608a1))
* **effects:** offer an effect only where it applies ([e6d93af](https://github.com/o2csi/candeo/commit/e6d93afcff2f5c4705edac12b2e3cdf35244482d))
* **games:** Dota 2 through Valve's game state integration ([d2afe06](https://github.com/o2csi/candeo/commit/d2afe061f7cf93d8cdb5d78edfc17d21ca16bd46))


### Bug Fixes

* **automations:** a game's rule stays on while the game is connected ([a9bde37](https://github.com/o2csi/candeo/commit/a9bde375e34de9b5a462e4bf3e8dccc912bb693b))

## [0.17.0](https://github.com/o2csi/candeo/compare/v0.16.0...v0.17.0) (2026-09-27)


### Features

* **devices:** a write wire for reports on the interrupt pipe ([eeac95e](https://github.com/o2csi/candeo/commit/eeac95ed9abae7a7481be385010003d1676498c1))
* **devices:** an interface and a usage page may match without a usage ([69147d5](https://github.com/o2csi/candeo/commit/69147d5384dafbe4042e8a7f4c4941e11a0c3d8e))
* **devices:** ASUS ROG and TUF definitions to verify ([9af4aff](https://github.com/o2csi/candeo/commit/9af4affec8682ce7b67dcfc77d0e155c651d525f))
* **devices:** HyperX Alloy Origins and Elite 2 definitions to verify ([07bfe4c](https://github.com/o2csi/candeo/commit/07bfe4cecb046e3afb93d08a698b4262dfa87c98))
* **devices:** Logitech G815, G813 and G915 definitions to verify ([51d3c55](https://github.com/o2csi/candeo/commit/51d3c55c4e89488ab455802adbeb1fae95f0c85e))
* **devices:** match an interface and a collection together ([0471ede](https://github.com/o2csi/candeo/commit/0471edecdfe9453fc3cb41e0df53e684e857f909))
* **devices:** SteelSeries Apex definitions to verify ([0013fd2](https://github.com/o2csi/candeo/commit/0013fd2bd52e6720c033d6bbc837100e6bbd33bb))


### Refactoring

* **devices:** share OpenRGB's key names between generators ([1a6a7f4](https://github.com/o2csi/candeo/commit/1a6a7f414c9874714632522f9aafb8fbeb7a6a14))
* **devices:** share the key tables between generators ([594a993](https://github.com/o2csi/candeo/commit/594a993eeb4bc485e191254965156a3f3023af77))


### Documentation

* LampArray set aside, and what the format really lacked ([dfbef75](https://github.com/o2csi/candeo/commit/dfbef75f29382d7cbda1e023075bf8e694dfb3b3))
* the DeathStalker describes itself through LampArray ([dd4fc48](https://github.com/o2csi/candeo/commit/dd4fc48486dcdc20e5b519e783f2c45cae8b0c4c))
* what other keyboard brands would take ([a0d5de7](https://github.com/o2csi/candeo/commit/a0d5de7b53033d2ae59d9118d2a2ce579d723344))

## [0.16.0](https://github.com/o2csi/candeo/compare/v0.15.0...v0.16.0) (2026-09-27)


### Features

* **devices:** fifteen unverified Razer keyboard definitions ([66e8977](https://github.com/o2csi/candeo/commit/66e8977feaa01db728e40a05eeed5e0071d570bc))
* **devices:** link to the website's list of devices ([8d8fac9](https://github.com/o2csi/candeo/commit/8d8fac99c484fd3ab9c9f48862f3959d153b9c2a))
* **games:** connecting a game makes its while-playing rule ([c0f095d](https://github.com/o2csi/candeo/commit/c0f095d0ec81f6ceb3b4a2d6beabe623d443e759))


### Bug Fixes

* **devices-chip:** keep the list open while a choice is saved ([d10ac1a](https://github.com/o2csi/candeo/commit/d10ac1a0e0ca3e8323b05a9867cdccbedf56413e))


### Documentation

* point to the Razer keyboards waiting to be tried ([43299fd](https://github.com/o2csi/candeo/commit/43299fdecc6adabd6b4e83512f74a03f29d39eee))
* the DeathStalker does not check the transaction byte ([1163b61](https://github.com/o2csi/candeo/commit/1163b614d6b08272a262d99fc641764589257a4f))

## [0.15.0](https://github.com/o2csi/candeo/compare/v0.14.0...v0.15.0) (2026-09-27)


### Features

* a Games tab behind a switch in Settings, and game effects apart ([ad4d83a](https://github.com/o2csi/candeo/commit/ad4d83aee88a80adc4f4942b7bcb23f9dc97d74c))
* choose devices from a list, and name the games switch by its API ([05c6578](https://github.com/o2csi/candeo/commit/05c65785f26a83b2c327a3dd99c68b79b58641b4))
* connect Counter-Strike 2 from Settings, Games ([c68fd78](https://github.com/o2csi/candeo/commit/c68fd788b7775438463f8560c3cfb24d4fabf684))
* derive four unverified DeathStalker V2 definitions ([7d470dc](https://github.com/o2csi/candeo/commit/7d470dcf9b3f94522032a44dea38b00a8c33be55))
* games behind a switch, rules on any value, effects for a game ([1a4b95c](https://github.com/o2csi/candeo/commit/1a4b95c19c6fbf40d7393493f28983a210baf7cc))
* receive Counter-Strike 2's game state as signals ([14d82d7](https://github.com/o2csi/candeo/commit/14d82d79acd8a3dec58cb3054d8bf404a8a3082f))
* ship a Counter-Strike 2 effect ([ae8e5a0](https://github.com/o2csi/candeo/commit/ae8e5a0d191d9fd484bdfa6432e45f34f4c7b2e9))


### Documentation

* a Games page, and Counter-Strike 2 on the landing page ([245bb33](https://github.com/o2csi/candeo/commit/245bb3362ee529ff0bc8770d1882db6c889a283a))
* add install, build-on-Candeo and describe-a-device pages ([7956f5f](https://github.com/o2csi/candeo/commit/7956f5fb072ec4426a90f3e6e3fb91a39c5ebe62))
* design receiving Valve's game state integration as signals ([8d7ac72](https://github.com/o2csi/candeo/commit/8d7ac720ad1b1dc5a08d6278aef7e220a55cc07f))
* games behind a switch, in a tab of their own ([fdc3e81](https://github.com/o2csi/candeo/commit/fdc3e81bacb82d8dbf3db43edd48c29bb4ef0479))
* lead the landing page and README with getting started ([f2ceacf](https://github.com/o2csi/candeo/commit/f2ceacf085d16b89cfc2cfc2e1f59098b1b33725))
* list the definitions to verify, with an issue form ([2cde213](https://github.com/o2csi/candeo/commit/2cde21364db75f8ab8dab503d2d26d46f8b49061))
* send the computer's load to Candeo as signals ([829a347](https://github.com/o2csi/candeo/commit/829a347522c5c1eaeed8d70316e9950752c3e67e))
* unverified device definitions, and what OpenRazer sends ([7a2446f](https://github.com/o2csi/candeo/commit/7a2446fe59c8e57093fd00dcf5d5a8cc20b79b2b))


### CI/CD

* delete the CI runs GitHub holds on the release pull request ([4d8df70](https://github.com/o2csi/candeo/commit/4d8df70a73151713cc978bfbc9428c6c3274ff08))

## [0.14.0](https://github.com/o2csi/candeo/compare/v0.13.0...v0.14.0) (2026-09-26)


### Features

* choose which definition drives a device on its card ([4e16e26](https://github.com/o2csi/candeo/commit/4e16e2627381a4cc5c483904f6b5da01fbe811c4))
* describe the Alienware m18 R1 keyboard as a definition ([36f24ce](https://github.com/o2csi/candeo/commit/36f24ce1a18dd520259e50ee28fd0cad8d367317))
* describe the Razer DeathStalker V2 Pro as a definition ([29c4ce9](https://github.com/o2csi/candeo/commit/29c4ce988fcc5a7e84e96c08da1bef6963dc1c5a))
* document device definitions in a schema editors read ([f555677](https://github.com/o2csi/candeo/commit/f555677b19f059032236bd38e5f81dd42e218d9b))
* draw a firmware effect's legend from the pattern it declares ([2c46b2c](https://github.com/o2csi/candeo/commit/2c46b2c61d57769107bdc77f49eb096adb3630c3))
* draw discs, arches and a device outline in the simulator ([b9a39c8](https://github.com/o2csi/candeo/commit/b9a39c85590d282bf2b170a11255ff129b9c8aab))
* edit device definitions in the app, checked against the schema ([288e538](https://github.com/o2csi/candeo/commit/288e5382acefe559846a9b41f60afabf5d2f673f))
* find, comment and move lines in the editors, and list shortcuts ([18f5518](https://github.com/o2csi/candeo/commit/18f551812d3bbb2ddb83fafab7222dab08f9aed9))
* give lights a shape and devices an outline, zones seen from behind ([984873e](https://github.com/o2csi/candeo/commit/984873e9dda1662f47003f677f7a47f00a886a86))
* list every definition of yours and call the page action Refresh ([355af46](https://github.com/o2csi/candeo/commit/355af46ed6ed3b53f5bae2130c3c2732214242d6))
* load a device definition only if the schema accepts it ([83495ab](https://github.com/o2csi/candeo/commit/83495abb24a7111b45f766056ce37bfc745fe745))
* name firmware effects in their device definition ([242f6ce](https://github.com/o2csi/candeo/commit/242f6ce2357063f8ce56db9e122be7ee6ae24033))
* name the comment key after the keyboard, and open shortcuts with F1 ([56392ae](https://github.com/o2csi/candeo/commit/56392ae282b5cc25591ffcc88726aa97554557ec))
* read devices from definition files through one interpreter ([0fc2b95](https://github.com/o2csi/candeo/commit/0fc2b95d78ce000b4bb88390136b23e7ce5fe02a))
* read your device definitions from a folder, listed below built-in ([33ccbf2](https://github.com/o2csi/candeo/commit/33ccbf2b3bd74d718537582425ded22cbe259900))
* save with Ctrl+S in the editors, put in shape first ([49a9273](https://github.com/o2csi/candeo/commit/49a9273f9685ac864b74d2ec3ad3cbd368fbe718))
* show plugged-in devices first and copy a definition to yours ([c70009b](https://github.com/o2csi/candeo/commit/c70009b0477f6e10df95091c5764262e7e0ee5e3))


### Bug Fixes

* breathe each colour out of black and back in the legend ([bdf8bc1](https://github.com/o2csi/candeo/commit/bdf8bc1475033f6a0af4869128d5f529b8ffdbc9))
* learn the comment key by typing where the layout is not readable ([01f9f06](https://github.com/o2csi/candeo/commit/01f9f061a56fb34671a5ad209bd6059a209172d4))
* light the Alienware zones through the maker's live preview ([dc0a331](https://github.com/o2csi/candeo/commit/dc0a33165712b09c3f9f56f566079d12c6ec9f0b))
* take the Alienware keyboard back from its firmware animation ([9d73fdb](https://github.com/o2csi/candeo/commit/9d73fdb48308c997ea8fcc70e9c37c277a4889b9))


### Refactoring

* choose Status row's colour with statements ([3228251](https://github.com/o2csi/candeo/commit/3228251b74f8ba10566c963e25e633efec499869))
* drive the Alienware zones from their definition file ([549277d](https://github.com/o2csi/candeo/commit/549277d8bbabd646837afa44098aa6f2c6465f06))
* drop the Rust Alienware keyboard family for its definition ([437d219](https://github.com/o2csi/candeo/commit/437d2191c15d92152da1f4d14e8873b873981d99))
* drop the Rust Razer layout and family for its definition ([34bbc25](https://github.com/o2csi/candeo/commit/34bbc2584261640882a764fad25da4ad72ce8fc7))
* spell a definition's checksum and command out, add sum ([24d091d](https://github.com/o2csi/candeo/commit/24d091d9671e33b2826c594a4abfeedb2dce675d))


### Documentation

* choose which definition drives a device ([3398d69](https://github.com/o2csi/candeo/commit/3398d69fb4862d3965ade554edd3349284a84774))
* correct the Alienware zones survey with the 2026-09-25 capture ([862d678](https://github.com/o2csi/candeo/commit/862d67871b1492a555e6214c03a9a18b0f1ac2ea))
* design devices as definition files, built in and yours ([ebd21c8](https://github.com/o2csi/candeo/commit/ebd21c858111c08cc25d0223475354acaa793f90))
* design drawing a device as it is seen, with shapes and an outline ([fc8cc5a](https://github.com/o2csi/candeo/commit/fc8cc5a446bf5dffbfc7248b103c99b879754f54))
* name firmware effects in their device definition ([2f68518](https://github.com/o2csi/candeo/commit/2f685180e3d438def8ed45a35d9220b8743e0add))
* note the power button holds still under the live preview ([fcb0f72](https://github.com/o2csi/candeo/commit/fcb0f72920c025ff183a0cfd9b455f86a95f02c8))
* say definitions are edited in the app and reopen their device ([918c238](https://github.com/o2csi/candeo/commit/918c23894e55fcf342c6c036d8c74d00b7571735))
* say what a firmware effect looks like in its definition ([9f6c25b](https://github.com/o2csi/candeo/commit/9f6c25babf62c62f3614900f2eb91a3f6e98eaa8))

## [0.13.0](https://github.com/o2csi/candeo/compare/v0.12.0...v0.13.0) (2026-09-25)


### Features

* dim a device's frames with the sound or a signal ([a5b2615](https://github.com/o2csi/candeo/commit/a5b26154471b722ca80c47334b52b4d1f6aaea49))
* draw the key-press mark as a key pressed down ([ee5a0ac](https://github.com/o2csi/candeo/commit/ee5a0ac3a1adfdc678346cf7f1a6fa1ee63c3159))
* effects that react to the sound playing ([5888ac5](https://github.com/o2csi/candeo/commit/5888ac571cc59eaa991110b7dd4014e9c57daeb4))
* let a device's brightness follow the sound or a signal ([788a59d](https://github.com/o2csi/candeo/commit/788a59dc26e16f2bca039e7f2b1ba7c4996171e8))
* let any setting follow the sound, tuned once in Settings ([fdfc857](https://github.com/o2csi/candeo/commit/fdfc857202de4ef7d0c89dde104aa391b5a24673))
* let beat effects set their own sensitivity ([0cbd686](https://github.com/o2csi/candeo/commit/0cbd6867326d9ecb060a9552514b17abc27985ca))
* mark effects that react to key presses in the list ([d76dcd4](https://github.com/o2csi/candeo/commit/d76dcd4fadc9c16b004a5a883ee7c24a0d10e5d3))
* move Aurora on the beat and at the song's tempo ([7d20426](https://github.com/o2csi/candeo/commit/7d204267321235ac682ef4015db8889390a8eba9))
* replace Ambience with Aurora ([d4176bf](https://github.com/o2csi/candeo/commit/d4176bfeddba07a293a94dd85411faed1c0bbfc4))


### Bug Fixes

* keep Aurora vivid and contrasted on the keyboard ([985ede9](https://github.com/o2csi/candeo/commit/985ede9ca87c8f7e47ae6de189df1f0c19abfb99))
* keep settings from the rule's effect during an interruption ([501f7d0](https://github.com/o2csi/candeo/commit/501f7d08720505b9d12711da14519d759bbf27ea))
* keep the sound tuning out of the window's settings mirror ([af048c2](https://github.com/o2csi/candeo/commit/af048c2107590b034e6701742ebbae2269681e91))
* preview the applied effect while a rule interrupts its device ([f3548ce](https://github.com/o2csi/candeo/commit/f3548cef72c7f3313ccccf8741c85de60b82bbac))


### Documentation

* add a guide to writing effects on the site ([0cff2fb](https://github.com/o2csi/candeo/commit/0cff2fbebd1f2248b674fe6488e1e6f7dd13bdd1))
* colour the site's code when it is built ([e3dba4f](https://github.com/o2csi/candeo/commit/e3dba4fcc4d469b2037941153c3c2834fe672922))
* design a brightness that follows the sound or a signal ([cb586f4](https://github.com/o2csi/candeo/commit/cb586f4123006a978ea38b9e4d149c0485286c22))
* document the sound on the site, the README and the privacy policy ([c09eb20](https://github.com/o2csi/candeo/commit/c09eb209d758eebc034eec3259424d7088b092f8))
* run the home page's example on a lit keyboard ([6bbfbe7](https://github.com/o2csi/candeo/commit/6bbfbe7068c7ea19ddaa2cb7b241ea5d994418a5))
* say a device's brightness can follow the sound or a signal ([22bf365](https://github.com/o2csi/candeo/commit/22bf36525c4a762d817a4986a0e0d728b6aaa28b))
* shorten the README and move the Linux notes to docs/linux.md ([26f32db](https://github.com/o2csi/candeo/commit/26f32db914b492d0b3f8759c72c44f07aa4b054f))
* show the shipped effects and fresh screenshots on the home page ([ab19ef4](https://github.com/o2csi/candeo/commit/ab19ef47bb8cec1fd9384001188ee2da01237d80))
* turn off ligatures in the site's code ([1c1561b](https://github.com/o2csi/candeo/commit/1c1561b5207e2676411da04a5d39859a58040697))

## [0.12.0](https://github.com/o2csi/candeo/compare/v0.11.0...v0.12.0) (2026-09-24)


### Features

* give Clock the smooth, sharp and still displays ([38d740f](https://github.com/o2csi/candeo/commit/38d740f2a6dfe62b25326284ac39494953e7b3d7))
* scroll any text across the keyboard, typed or from a signal ([a749d8e](https://github.com/o2csi/candeo/commit/a749d8ea8eadb6a08529cac3af9303f531cd8d16))
* scroll text smoothly, or hold it still a page at a time ([ecfef62](https://github.com/o2csi/candeo/commit/ecfef6222558e2c10631d3c566aa60a713c83a6e))


### Documentation

* add Clock's display to the Store's What's new ([5aab6a2](https://github.com/o2csi/candeo/commit/5aab6a2228457a869abe027097f7789a1ba3a4c3))
* put Scrolling text first in the Store's What's new ([2a53d20](https://github.com/o2csi/candeo/commit/2a53d20d3c0cbfcc789d60b287bf3dc074b3b52b))


### CI/CD

* frame the Store's What's new with its version and notes ([f663de7](https://github.com/o2csi/candeo/commit/f663de7abb85cc9714ebc3e9e14f41fd95110a66))

## [0.11.0](https://github.com/o2csi/candeo/compare/v0.10.0...v0.11.0) (2026-09-24)


### Features

* mark effects that read a signal, and say when signals are off ([d60dc08](https://github.com/o2csi/candeo/commit/d60dc088db88856bef0256e4337d916165509c2c))
* mark the applied effect with a check ([f771872](https://github.com/o2csi/candeo/commit/f7718720f936cc04a287d6d888acae4d47eb1162))


### Bug Fixes

* report a syntax error in an effect file ([c6eceaf](https://github.com/o2csi/candeo/commit/c6eceaf211d0a5b1bb3a64c79d7fe3bb87f88202))


### CI/CD

* gather the Store's What's new from news fragments ([76a0dfa](https://github.com/o2csi/candeo/commit/76a0dfa62d50ade75441a0acf71143797871e810))
* run the packaging tests ([e49aa3c](https://github.com/o2csi/candeo/commit/e49aa3cbcdcdd5dceec45d368427af8bbcb1fbf6))

## [0.10.0](https://github.com/o2csi/candeo/compare/v0.9.0...v0.10.0) (2026-09-24)


### Features

* an effect's settings and its code can read signals ([145cab3](https://github.com/o2csi/candeo/commit/145cab3fa33456c2b544565d7677ad1b01cc3e29))
* bind effect settings to signals in the settings form ([09a46c9](https://github.com/o2csi/candeo/commit/09a46c91ae10b79d0bc427a74312fdd0c6cb0235))
* mark effects that read every signal in the gallery ([deb4c33](https://github.com/o2csi/candeo/commit/deb4c332d7e9f6d140cc5b8a7bfa1342b7a5b632))
* Settings shows what each signal drives ([3cc62e2](https://github.com/o2csi/candeo/commit/3cc62e27f4e41f38ebec2c326fcd2bc979cd7c4a))
* Status row shows one key per signal on the top row ([3ea6408](https://github.com/o2csi/candeo/commit/3ea640855f50cfbc64c21a56c2e78063bd38fc9e))


### Bug Fixes

* a signal name is taken once typing pauses, and waiting says so ([66b02d3](https://github.com/o2csi/candeo/commit/66b02d3db9536ac201df29c6f0aab0e3fbe216db))
* the log names no network address the API listens on ([a83403d](https://github.com/o2csi/candeo/commit/a83403df97cb8621d335bdc1f3a47ad08f9b2784))


### Documentation

* a sender's value reaches only what someone bound or ruled ([3ee834a](https://github.com/o2csi/candeo/commit/3ee834a92ce4eff5d1e3a59abd55a91b0ac5cd64))
* a setting can read a signal ([13a1eda](https://github.com/o2csi/candeo/commit/13a1eda48ec4c5aae2b170eecbb56282575a463e))
* a signals page on the site ([b7bb282](https://github.com/o2csi/candeo/commit/b7bb28270c444807d53db454570b6a3986e340b4))
* sixteen effects, and Meters as an example of reading signals ([e7a2ef9](https://github.com/o2csi/candeo/commit/e7a2ef9b4a14b9232ef9bc3431de95cf8d9ba846))
* the 0.10.0 listing says what Settings shows of signals ([3019411](https://github.com/o2csi/candeo/commit/3019411d353dc9f3b2c43ad2c0132fa44e772632))
* the site and the Store listing describe settings following signals ([1947409](https://github.com/o2csi/candeo/commit/194740937a62a97b3f824d5c62710c9d2fcbb3a6))
* the Store description and features say what signals drive now ([7036ee0](https://github.com/o2csi/candeo/commit/7036ee000af87b579e2df70a440e1caa969d47e9))

## [0.9.0](https://github.com/o2csi/candeo/compare/v0.8.0...v0.9.0) (2026-09-23)


### Features

* a rule can be written to wait for a signal ([eed0631](https://github.com/o2csi/candeo/commit/eed063109a011d1078f9929a87a4fc87ddcbd635))
* a rule can wait for a signal ([cf624a2](https://github.com/o2csi/candeo/commit/cf624a2f4a35a311837a9771a9bf3e77fdddccd3))
* other software sets named values over HTTP ([5b4eb9d](https://github.com/o2csi/candeo/commit/5b4eb9d6f67fcde8412bb37612b1d14ef40ccb17))
* the Settings tab shows and sets the signals API ([f9caec4](https://github.com/o2csi/candeo/commit/f9caec4f1ff8577c5fab23f58aaf8b35c85376fb))


### Bug Fixes

* the reset confirmation says the rules go too ([615b303](https://github.com/o2csi/candeo/commit/615b303d5ba51941d8c452a9c33c3ed01ac424fd))


### Documentation

* how to send a signal, and the commands behind Settings ([0e11a42](https://github.com/o2csi/candeo/commit/0e11a42377ea1bb957f6f46930ce0a6b0731b398))
* one signal trigger, a usable command, and the bag for authors ([e4ccd32](https://github.com/o2csi/candeo/commit/e4ccd326942894ede8eb50739b41984613fc1a1d))
* signals arrive over HTTP only, on chosen interfaces ([816f71e](https://github.com/o2csi/candeo/commit/816f71e3b715c1bfc939183b005fa849e97fd11e))
* the landing page shows signals ([16cf4d3](https://github.com/o2csi/candeo/commit/16cf4d3a0a15da42489c80f34cbe7169eecd2d90))
* the privacy policy and the site describe signals ([8428c62](https://github.com/o2csi/candeo/commit/8428c626c0164e3ec7d09b9ed68c1932ccc47064))
* the roadmap keeps what signals still lack ([59076ee](https://github.com/o2csi/candeo/commit/59076ee0241a8ad90f41ce2ded5b0c43a1937ee3))
* the site offers the Microsoft Store ([35caa9d](https://github.com/o2csi/candeo/commit/35caa9d39037d6e629276a0f92936489a33b5320))
* the Store listing describes 0.9.0 ([2a8d568](https://github.com/o2csi/candeo/commit/2a8d568ce514df7e54c01fb802edaa7758d8c26e))
* the Store listing lists its features ([406f711](https://github.com/o2csi/candeo/commit/406f71126aa44dd05598734152def74faac6a625))


### CI/CD

* the Store features come from the listing too ([4d0f490](https://github.com/o2csi/candeo/commit/4d0f490da0b97e9383122780ff55031c16893222))

## [0.8.0](https://github.com/o2csi/candeo/compare/v0.7.0...v0.8.0) (2026-09-23)


### Features

* a device family is a trait, and a layout says its addresses ([9186685](https://github.com/o2csi/candeo/commit/918668578e4dca11105941257ed46775b61ae405))
* a device says what its lights are ([796e33b](https://github.com/o2csi/candeo/commit/796e33bf88357ed4a8fafa99bf5174a0067a75ff))
* a firmware effect can be given a colour ([392ab98](https://github.com/o2csi/candeo/commit/392ab98907132165c301e7f86470ba65aa38db0a))
* a firmware effect is illustrated in the simulator ([9dc4e78](https://github.com/o2csi/candeo/commit/9dc4e7856096b882b81ad65a0ec8bbed410cc6a4))
* a firmware effect is named, not enumerated ([1c01798](https://github.com/o2csi/candeo/commit/1c017982133c90cc61b283f865ee0ee6af0e19e8))
* a layout says which effects its firmware runs ([bb13a17](https://github.com/o2csi/candeo/commit/bb13a17e76c790c0dcda07acbec74cc4c4dca6c3))
* a setting reaches the running effect, firmware included ([0260684](https://github.com/o2csi/candeo/commit/026068441277785c2d4081332fa18de9df1cfded))
* an error message can be selected and closed ([bfc09a4](https://github.com/o2csi/candeo/commit/bfc09a4033154040799099534db7f59162ee43c1))
* apply comes back when a firmware colour changes ([ba7164e](https://github.com/o2csi/candeo/commit/ba7164e824dc294b2786d6aa21f3e44ed1583cdd))
* candeo drives the Alienware m18 R1 keyboard ([0bdb546](https://github.com/o2csi/candeo/commit/0bdb5468f020883cfcf3db2e59cce20393d0366f))
* candeo drives the m18 R1 zones ([c201d90](https://github.com/o2csi/candeo/commit/c201d9024a3247f2d41bc100bd92458682b121c8))
* changing a firmware effect's colour reaches the device ([374998e](https://github.com/o2csi/candeo/commit/374998e1f971ce0a04201cb4c1a6db7f37453228))
* the m18 R1 effects take their maker's names ([3668072](https://github.com/o2csi/candeo/commit/3668072cf433de9735b7b001d54de6c96b0bee4d))
* the m18 R1 offers the seven effects its firmware shows ([a22005c](https://github.com/o2csi/candeo/commit/a22005c2ab3eb7bbb54369a4a10e30ea7c904d33))
* the reports of the Alienware m18 R1 keyboard ([e329d26](https://github.com/o2csi/candeo/commit/e329d26eb96e8bed0c118f120eb3805567bef710))


### Bug Fixes

* a device that refuses writes is not called the keyboard ([2558e04](https://github.com/o2csi/candeo/commit/2558e0401111fde74a6116032c58897b9081e0d6))
* a device write failure can be closed ([92b3d3f](https://github.com/o2csi/candeo/commit/92b3d3f5e4505c06e29c8febaa71dbbaa79f1faf))
* a firmware effect is never missing from the folder ([9e85cb5](https://github.com/o2csi/candeo/commit/9e85cb575dfcc13255eaa4d529f2c425449ba4c2))
* a firmware effect may keep its settings ([d068e80](https://github.com/o2csi/candeo/commit/d068e80690235dc3cce6002250c10987e0d5628c))
* a frame that does not fit the layout is not drawn ([321bd4b](https://github.com/o2csi/candeo/commit/321bd4b486c0733342f014bba979d2a367be6d3f))
* every error on screen can now be closed ([2d074e7](https://github.com/o2csi/candeo/commit/2d074e718ea3153c4f854875c26551ba7115120d))
* the cross on an error message actually appears ([2a0cd9e](https://github.com/o2csi/candeo/commit/2a0cd9e27717484908f670e2a61840038f43fe38))
* the illustration is drawn when read, not stored ([6e88ea0](https://github.com/o2csi/candeo/commit/6e88ea0be2afe8030ca31a1466a1b3d6aa27eea8))
* the m18 R1 dims with 83 38 9c, after a frame ([523d823](https://github.com/o2csi/candeo/commit/523d8239b17c3045871e89b4eb71ad825327f79d))
* the m18 R1 zones write to the common target ([5854a9a](https://github.com/o2csi/candeo/commit/5854a9a7bb5487307c2ad8d461e7dfc69f2342c4))
* the write messages name a device, not a keyboard ([7199cc3](https://github.com/o2csi/candeo/commit/7199cc3fe3774e610af2f044990366b6de992f64))


### Refactoring

* the app entry, router and shell are in English ([2b8e3b1](https://github.com/o2csi/candeo/commit/2b8e3b1133d9d17b784d11cb5e32695a7a90950d))
* the effects API is documented in English ([dbfde64](https://github.com/o2csi/candeo/commit/dbfde647e8cb4374f0eaedaf134176c2782fb817))
* the effects runtime scripts are commented in English ([272a496](https://github.com/o2csi/candeo/commit/272a4963b7d9a8ff979f3bbe6814861eae6a5776))
* the front end's composables and API are in English ([e530490](https://github.com/o2csi/candeo/commit/e530490abe6158ae2ed461c8f875581c1e2dde5e))
* the keyboard and editor modules are in English ([cc7d052](https://github.com/o2csi/candeo/commit/cc7d052ad7149aca23de5038f87285eb56c232b5))
* the last French in the Rust code is in English ([6081dea](https://github.com/o2csi/candeo/commit/6081dea8801795910b6739026f9e05961cd9a043))
* translate the views and components into English ([f33a219](https://github.com/o2csi/candeo/commit/f33a2192e3f4a8a51e88c6e57597cffa8eeac97e))


### Documentation

* how a release reaches the Store and winget ([5912db5](https://github.com/o2csi/candeo/commit/5912db56b6211c6d8ef3f730401ed48e87378aa4))
* how the m18 R1 zones are written, and which is which ([81fc3a8](https://github.com/o2csi/candeo/commit/81fc3a8ac6248499db6130717ff8787ab40a02ce))
* survey the Alienware m18 R1 lighting ([c631671](https://github.com/o2csi/candeo/commit/c631671a25ba898ca68685236a007f381e3cd28a))
* the design documents say what is built ([0476257](https://github.com/o2csi/candeo/commit/0476257e5fddc972ad88df544a883b9ea8ae069a))
* the devices page and the README list the m18 R1 ([d6f13de](https://github.com/o2csi/candeo/commit/d6f13dedc360ff25df74dd2f2b70a4b6f44009ab))
* the m18 R1 brightness cannot be read back ([284e01d](https://github.com/o2csi/candeo/commit/284e01d51973cd6f05140f79c3a0eff16444d89c))
* the m18 R1 keyboard is a grid, and takes what we write ([6294ce4](https://github.com/o2csi/candeo/commit/6294ce4b1443174f819b6be99bf0c6d3c32f1653))
* the m18 R1 keyboard takes 29 frames a second ([2676848](https://github.com/o2csi/candeo/commit/26768485d56bf2841a47708d1b2b250f3725ab9c))
* the m18 R1 zones can stop applying, for everyone ([fb08781](https://github.com/o2csi/candeo/commit/fb087818ea8aa5f446d7206ed7b12115f5d47e01))
* the m18 R1's brightness command, and its key map ([b64c4ef](https://github.com/o2csi/candeo/commit/b64c4ef97bc5f60b97fcb835545dd39744039e0f))
* the new comments are in English ([6a2da83](https://github.com/o2csi/candeo/commit/6a2da8318d8f97b3c9b9f53df3e79b1c9725fd1c))
* the new effect template is commented in English ([56c5d22](https://github.com/o2csi/candeo/commit/56c5d223378a2a52d3a0f0a5a7c6087c070e355b))
* the README's structure and effect example are in English ([9425de7](https://github.com/o2csi/candeo/commit/9425de73b9b48e1cf9ba9a3a04571fd15676201e))
* the Store description drops two claims ([b2b9d63](https://github.com/o2csi/candeo/commit/b2b9d63e558aceb2047b14bdacba1e31eadd335f))
* the Store description leads with what Candeo gives ([219802b](https://github.com/o2csi/candeo/commit/219802bb953b3764dea5aeab24c7c4deb41b8522))
* the Store listing describes 0.8.0 ([673f2e5](https://github.com/o2csi/candeo/commit/673f2e5290c8f6019baba55d40d624598b6bb9ad))


### CI/CD

* send each release to the Store and to winget ([0483e21](https://github.com/o2csi/candeo/commit/0483e218ea300419dc490571bca8280e2138dfaf))

## [0.7.0](https://github.com/o2csi/candeo/compare/v0.6.0...v0.7.0) (2026-09-17)


### Features

* automations can wait for the computer to be idle ([0118d21](https://github.com/o2csi/candeo/commit/0118d21c5edfc27e239c34d850758e1e2d8e47c1))
* the Automations tab offers the idle trigger ([4e1f740](https://github.com/o2csi/candeo/commit/4e1f7401e1f149259e56ba3da592dd1c0818b59c))


### Bug Fixes

* effect settings keep the order the effect declares them ([7cdb4ce](https://github.com/o2csi/candeo/commit/7cdb4ce7b676d433e633aad317e0a231afa6bea4))


### Documentation

* settings order and the cache record format ([03c039f](https://github.com/o2csi/candeo/commit/03c039ffa06deb734e03a1a59933c10db640f492))
* the idle trigger in the design and the command reference ([efd92ac](https://github.com/o2csi/candeo/commit/efd92ac44002173276432208ed2d90ff19930ff5))
* the Store listing describes 0.6.0 ([a58f5e0](https://github.com/o2csi/candeo/commit/a58f5e0a26bd2ef6451877a2898638cddf56ff3b))

## [0.6.0](https://github.com/o2csi/candeo/compare/v0.5.1...v0.6.0) (2026-09-17)


### Features

* a devices page on the site, with a filter ([499ce50](https://github.com/o2csi/candeo/commit/499ce50794f598120e404453aad3e2d0a4891889))
* a page for the project, at o2csi.github.io/candeo ([ade11ea](https://github.com/o2csi/candeo/commit/ade11ea4d33d05169a6eb3322d08db97bedbebd0))
* automations, rules that interrupt the effect on a device for a while, written in cron ([3b8c8d4](https://github.com/o2csi/candeo/commit/3b8c8d40d8387304fab2b8cb41b289c8c52eea1f))
* Clock, a shipped effect that scrolls the time across the keyboard ([5a8117b](https://github.com/o2csi/candeo/commit/5a8117b73f414cd04ff65e237a10194ad49d077b))
* copy buttons on the site's commands and code ([50b8529](https://github.com/o2csi/candeo/commit/50b85293ec2bdfe33279af7d698675116fda1de4))
* effects can read the clock ([5a8117b](https://github.com/o2csi/candeo/commit/5a8117b73f414cd04ff65e237a10194ad49d077b))


### Documentation

* a privacy policy, which the Store listing asks for ([36beea7](https://github.com/o2csi/candeo/commit/36beea7f71972dc58e09a0e97369deb1f19a0bfd))
* install by the winget moniker ([50b8529](https://github.com/o2csi/candeo/commit/50b85293ec2bdfe33279af7d698675116fda1de4))
* O2CSI links to its site ([9e0a738](https://github.com/o2csi/candeo/commit/9e0a738c2edf753fa8ade3e06b962764ff021296))
* position the site on devices, with a roadmap ([278c526](https://github.com/o2csi/candeo/commit/278c52665b3d30c7d93223eb1c389b3bf02a310c))
* the landing page stops counting devices ([#170](https://github.com/o2csi/candeo/issues/170)) ([446e40a](https://github.com/o2csi/candeo/commit/446e40a107e69ea40066feb0c43747586cde3110))
* the Store listing, in English and French ([e503812](https://github.com/o2csi/candeo/commit/e503812c84359ec61f51b115e90c338cb8f2eae0))

## [0.5.1](https://github.com/o2csi/candeo/compare/v0.5.0...v0.5.1) (2026-09-16)


### Bug Fixes

* the log folder is shown with ~, as every other path ([f14ce77](https://github.com/o2csi/candeo/commit/f14ce7747e62a7ef169289c1fc3dbe35aac9e333))

## [0.5.0](https://github.com/o2csi/candeo/compare/v0.4.0...v0.5.0) (2026-09-16)


### Features

* build the MSIX package for the Store ([0e23ec2](https://github.com/o2csi/candeo/commit/0e23ec2f5942091ffb70d01f92aa187f4792f488))
* launch at login in the Store version ([98ba2dd](https://github.com/o2csi/candeo/commit/98ba2dd73f1d4a2581bc3f8ac79299e43f17693b))
* manifests for the Windows Package Manager ([6bb519e](https://github.com/o2csi/candeo/commit/6bb519e970988d0bca5f7f57ea1afaffcac5c26e))
* tell people when a newer version exists ([b16cefe](https://github.com/o2csi/candeo/commit/b16cefe4815de13d3296b3d75b58a1055224701b))


### Bug Fixes

* escape the identity values written into the manifest ([4adc188](https://github.com/o2csi/candeo/commit/4adc1880141617e4023f85758ac2777e8d782883))
* text that was too pale to read ([db314ab](https://github.com/o2csi/candeo/commit/db314abfee5b05a371931239edb0014402be4c71))
* the startup task types are Windows only ([2a43561](https://github.com/o2csi/candeo/commit/2a435614cb01133b790e2afb970994f339058383))


### Refactoring

* take the repository from Cargo.toml ([91bbb98](https://github.com/o2csi/candeo/commit/91bbb98f3862dc57e2dba79db7ade82351213edf))


### Documentation

* AppData is not redirected in this package ([a63761c](https://github.com/o2csi/candeo/commit/a63761c2978c30b0bb1bed7bb9269a4ff632bc4b))
* the certification kit passes on the reserved identity ([df75d80](https://github.com/o2csi/candeo/commit/df75d80ce29fe1eb363955dbea538a1cdea0ee69))
* the package starts at login through a startup task ([19b8c74](https://github.com/o2csi/candeo/commit/19b8c7441f7fbe3cf0dbcd9f61f19f67e5ed6e3d))
* uninstalling the package leaves the data ([3a71bf3](https://github.com/o2csi/candeo/commit/3a71bf367a175f5403d6ecb5f15d3591055cc822))

## [0.4.0](https://github.com/oorabona/candeo/compare/v0.3.0...v0.4.0) (2026-09-16)


### Features

* name the executable candeo ([93ee21b](https://github.com/oorabona/candeo/commit/93ee21bdb7b78c0ffeadfbb120a1a81589a385f0))


### Bug Fixes

* give the window the icon the taskbar reads ([e73cc8e](https://github.com/oorabona/candeo/commit/e73cc8ef3ad21e978f2d1d5986fa10b3ee6e89de))
* show the application icon on the installer ([cc6a1a1](https://github.com/oorabona/candeo/commit/cc6a1a1278cdc92857a21d0b98d3456055039519))

## [0.3.0](https://github.com/oorabona/candeo/compare/v0.2.0...v0.3.0) (2026-09-15)


### Features

* add the backlit keycap application icon ([d99d4b7](https://github.com/oorabona/candeo/commit/d99d4b73ed2b4ceef7e86ef63044327b415cc449))
* **effects:** number duplicates instead of a translated suffix ([33c436f](https://github.com/oorabona/candeo/commit/33c436fceaf72a8e816356512cbdb1688c097115))


### Bug Fixes

* keep file and folder names lowercase ([0a729a6](https://github.com/oorabona/candeo/commit/0a729a6544ef64c1e956904124dbed9ee9649060))
* **log:** write the home directory as ~ in error messages ([5ea7e05](https://github.com/oorabona/candeo/commit/5ea7e051694cd7c1d492e682426df769d3b63b7c))
* **release:** same shipped bytes on every build, O2CSI as publisher ([e4abb5c](https://github.com/oorabona/candeo/commit/e4abb5c382698dac68539c34723403cdec0178cd))
* spell the product name Candeo everywhere ([9b667cd](https://github.com/oorabona/candeo/commit/9b667cdb8555f516c3b7e90b658b0b041da23cab))


### Refactoring

* drop the diamond from the tab rail ([f34b196](https://github.com/oorabona/candeo/commit/f34b1969228d60a1ce738c07c28a762a9ee5e455))

## [0.2.0](https://github.com/oorabona/candeo/compare/v0.1.0...v0.2.0) (2026-09-15)


### Features

* **effects:** shipped effects in the app folder, yours in Documents ([d709143](https://github.com/oorabona/candeo/commit/d70914323ac5f462d0caa5a82c9ba25b4d56d419)), closes [#125](https://github.com/oorabona/candeo/issues/125)


### Documentation

* effect sources, shipped and the user's ([fa06255](https://github.com/oorabona/candeo/commit/fa062553d91fa7c2ca35d2c543938903c0e80b41)), closes [#125](https://github.com/oorabona/candeo/issues/125)

## 0.1.0 (2026-09-15)


### CI/CD

* release pipeline with release-please ([c5c90e8](https://github.com/oorabona/candeo/commit/c5c90e83830be1974b044e2efd68c3674e5e0819))

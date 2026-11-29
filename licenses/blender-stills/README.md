# Open movie stills in onboarding and installer window

All are stills from Blender Foundation open movies, sourced from Wikimedia Commons, used unmodified (cropped for card display).

- Onboarding illustrations (4): files in `apps/desktop/src/assets/img/onboarding/`, embedded in desktop app at build time.
- Installer (dmg) window background: a five-frame "film strip" passes behind glass (`apps/desktop/src/dmg-background/`, exported to `apps/desktop/src-tauri/dmg/background*.png` in dmg). Uses onboarding `sintel-1.jpg`, `tos-01.jpg`, `bbb-frank.jpg` plus two images in `apps/desktop/src/dmg-background/img/`. Middle three frames behind glass are blurred.

| File | Source | License | Used in |
| --- | --- | --- | --- |
| `bbb-frank.jpg` | *Big Buck Bunny* (2008) © Blender Foundation - peach.blender.org | [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/) | Onboarding, installer window |
| `sintel-1.jpg` | *Sintel* (2010) © Blender Foundation - durian.blender.org | [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/) | Onboarding, installer window |
| `tos-01.jpg` | *Tears of Steel* (2012) © Blender Foundation - mango.blender.org | [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/) | Onboarding, installer window |
| `ed-emo-proog.jpg` | *Elephants Dream* (2006) © Blender Foundation / Netherlands Media Art Institute - orange.blender.org | [CC BY 2.5](https://creativecommons.org/licenses/by/2.5/) | Onboarding |
| `sintel-3.jpg` | *Sintel* (2010) © Blender Foundation - durian.blender.org | [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/) | Installer window |
| `tos-05.jpg` | *Tears of Steel* (2012) © Blender Foundation - mango.blender.org | [CC BY 3.0](https://creativecommons.org/licenses/by/3.0/) | Installer window |

A few other stills from the same series used by demo backend are in `apps/desktop/src/dev/img/`, demo build only, not in install packages.

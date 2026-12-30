# System requirements

[Back to the main page](../README.md)

| | At least | Better |
| --- | --- | --- |
| System | Windows 10, 64-bit | Windows 11 |
| Processor | Four cores, Intel Core 4th generation or AMD Ryzen | Six cores or more |
| Memory | 16 GB | 16 GB |
| Graphics card | Vulkan 1.3 and 6 GB | 8 GB or more |

## Tested

One PC with a Ryzen 9 5900X, 32 GB of memory, an NVIDIA RTX 4090 and Windows 11. Smaller cards were simulated on it. That shows how much memory the game needs, not how fast a smaller card is.

- At 2560x1440 the game takes about 4.5 GB of memory and about 6.5 GB of graphics memory. On smaller cards it gets by with less, about 3 GB on a simulated card with 4 GB.
- With less graphics memory the launcher picks smaller textures.
- AMD and Intel graphics cards have not been tested. The port uses only standard Vulkan features on them.
- Ray tracing needs a card with ray queries. DLSS needs an NVIDIA RTX card. FSR and XeSS need Microsoft's Visual C++ Runtime, which most PCs have.

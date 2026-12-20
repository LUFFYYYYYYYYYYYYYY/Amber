# Amber dependencies

Amber is independent software. No affiliation with OpenAI or the reference projects is implied.

The original Rust sources are under the MIT license at the project root. Cargo.lock records Rust crate versions. The Rust directory here includes license files from downloaded dependencies.

The packaged Vosk 0.3.45 native Windows runtime was taken from the win_amd64 wheel at https://pypi.org/project/vosk/0.3.45/ . Only DLLs are needed. Vosk API source and notices are at https://github.com/alphacep/vosk-api . Vosk and the small Russian 0.22 speech model are available under Apache 2.0. The model was obtained from https://alphacephei.com/vosk/models/vosk-model-small-ru-0.22.zip . The GCC runtime components libgcc_s_seh-1 and libstdc++-6 use GPLv3 with the GCC Runtime Library Exception. See the included texts. The MinGW-w64 winpthreads license is included separately.

Design and architecture references include [DeskDive](https://github.com/lymvista/DeskDive), [Freefall](https://github.com/walidboulanouar/freefall), [Open Skydive](https://github.com/Anil-matcha/open-skydive) and [divemakeup](https://github.com/web-casa/divemakeup). The overlay was implemented independently from the supplied image. No code from those projects is bundled.
The default engine uses [GigaAM v4](https://github.com/salute-developers/GigaAM) under the MIT license provided in gigaam/LICENSE. Weights and tokens were extracted from the [sherpa-onnx Russian-English transducer distribution](https://github.com/k2-fsa/sherpa-onnx/releases/download/asr-models/sherpa-onnx-nemo-transducer-punct-giga-am-v4-ru-en-2026-11-28.tar.bz2), SHA-256 e4221f872c942dd8b552df3c855eb7a7a01ab11893a0aceae7578bef2b5b2b23. [Silero VAD](https://github.com/snakers4/silero-vad) is under the MIT license. The [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) native runtime and Rust crate are version 2.0.4. Licenses for ONNX Runtime and Silero are included here.

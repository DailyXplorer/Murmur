"""Download only the pinned evaluation weights to a scratch directory."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
from urllib.parse import quote

REVISIONS = {
    "coreml": {"nano": "79acae34e5ca9a7f6c21615788db8fd67305423e",
               "2b": "3f6bb6d6f043ce1b3f642a1e879f3aea01ece01c"},
    "gguf": {"ultra": "a1539be1b849ea7463b88343e5277b373d0c4ea9",
             "nano": "e964315c3683c5c767418452ccce0819f455ac11",
             "2b": "c5ee570b152bafdede71a08da15a10526d889209"},
}
# FluidAudio 0.18.7 selects decoder v4 for both 2.0 models and does
# not implement the v5 interface present on the same repositories.
PACKAGES = {"cohere_encoder_v3.mlmodelc", "cohere_decoder_cache_external_v4.mlmodelc",
            "cohere_cross_kv.mlmodelc", "cohere_alignment_head.mlmodelc",
            "vocab.json", "alignment_tokenizer.json"}
CURL = ["curl", "-fsSL", "--retry", "4", "--retry-all-errors", "--max-time", "900"]


def fetch(root, backend, name):
    revision = REVISIONS[backend][name]
    org = "FluidInference" if backend == "coreml" else "handy-computer"
    suffix = "-nano" if name == "nano" else ""
    repo = f"{org}/cohere-transcribe-2.0{suffix}-{backend}"
    if name == "ultra":
        # The app downloads Nano on new CPU installations. Always obtain
        # the historical baseline from the same revision as the first run.
        repo = "handy-computer/parakeet-ultra-gguf"
    url = f"https://huggingface.co/api/models/{repo}/revision/{revision}?blobs=true"
    model = json.loads(subprocess.check_output([*CURL, url]))
    if model["sha"] != revision:
        raise ValueError("Unexpected revision")
    folder = "q8" if name == "nano" else "f16"
    found = set()
    for entry in model["siblings"]:
        path = entry["rfilename"]
        if backend == "coreml":
            if not path.startswith(folder + "/") or path.split("/")[1] not in PACKAGES:
                continue
            found.add(path.split("/")[1])
            target = root / name / path.split("/", 1)[1]
        elif name == "ultra" and path == "parakeet-ultra-Q8_0.gguf":
            target = root / "parakeet-ultra" / path
            found.add("gguf")
        elif path == f"cohere-transcribe-2.0{suffix}-Q8_0.gguf":
            target = root / (name + ".gguf")
            found.add("gguf")
        else:
            continue
        if not target.resolve().is_relative_to(root.resolve()):
            raise ValueError(path)
        target.parent.mkdir(parents=True, exist_ok=True)
        if not target.exists():
            subprocess.run([*CURL, "-o", target, f"https://huggingface.co/{repo}/resolve/"
                            f"{revision}/{quote(path)}"], check=True)
        # Large files have LFS SHA-256 digests, the rest are Git blobs.
        if "lfs" in entry:
            digest, expected = hashlib.sha256(), entry["lfs"]["sha256"]
        else:
            digest = hashlib.sha1(f"blob {entry['size']}\0".encode())
            expected = entry["blobId"]
        with target.open("rb") as stream:
            for block in iter(lambda: stream.read(1024 * 1024), b""):
                digest.update(block)
        if digest.hexdigest() != expected or target.stat().st_size != entry["size"]:
            raise ValueError(f"Bad digest or size for {path}")
    if found != (PACKAGES if backend == "coreml" else {"gguf"}):
        raise ValueError(f"Incomplete download for {repo}")
    print(f"Verified {repo} at {revision}", flush=True)


if __name__ == "__main__":
    for candidate in REVISIONS[sys.argv[2]]:
        fetch(Path(sys.argv[1]), sys.argv[2], candidate)

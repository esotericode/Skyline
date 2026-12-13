"""Collect license texts for the locked Windows x64 build and its build tools."""
import json
from pathlib import Path
import shutil
import subprocess
import sys

TARGET = "x86_64-pc-windows-msvc"


def output(*args):
    return subprocess.check_output(args, encoding="utf-8").strip()


def collect(stage):
    metadata = json.loads(output(
        "cargo", "metadata", "--locked", "--format-version", "1"
    ))
    tree = output("cargo", "tree", "--locked", "--workspace", "--target", TARGET,
                  "--edges", "normal,build", "--prefix", "none", "--format", "{p}")
    packages = {f"{p['name']} v{p['version']}": p for p in metadata["packages"]}
    used = {" ".join(line.split()[:2]) for line in tree.splitlines() if line.strip()}
    texts = {}

    def add(path):
        text = path.read_text(encoding="utf-8", errors="replace").strip()
        if not text:
            raise ValueError(f"Empty notice in {path.name}")
        return texts.setdefault(text, len(texts) + 1)

    apache = next(Path(p["manifest_path"]).parent / "LICENSE-APACHE"
                  for p in packages.values() if p["name"] == "anyhow")
    boost = Path(__file__).resolve().parents[1] / "docs" / "BSL-1.0.txt"
    lines = [
        "Skyline Windows x64 dependency notices", "",
        "The inventory covers the normal and build dependencies in the locked Windows",
        "Cargo tree. Numbers refer to the license texts below. The Rust standard",
        "library notices are included separately. SQLite is in the public domain.",
        "See https://sqlite.org/copyright.html. Final notice review is pending.", "",
    ]
    for key in sorted(used):
        p = packages[key]
        if p["source"] is None:
            continue
        directory = Path(p["manifest_path"]).parent
        files = [f for f in directory.iterdir() if f.is_file() and f.name.lower().startswith(
            ("license", "copying", "copyright", "notice", "unlicense")
        )]
        if p["name"] == "aws-lc-sys":
            files.append(directory / "aws-lc/LICENSE")
        if not files and "Apache-2.0" in (p["license"] or ""):
            files.append(apache)
        if p["license"] == "BSL-1.0":
            files.append(boost)
        if p["name"] == "epaint_default_fonts":
            files.extend((directory / "fonts").glob("*.txt"))
        if not files:
            raise ValueError(f"Missing notice for {key}")
        refs = [f"{f.name} [{add(f)}]" for f in sorted(files)]
        lines.extend([f"{key}   {p['license']}", p["repository"] or "", ", ".join(refs), ""])
    for body, number in texts.items():
        lines.extend(["=" * 72, f"[{number}]", body, ""])
    (stage / "THIRD-PARTY-NOTICES.txt").write_bytes("\n".join(lines).encode("utf-8"))
    rust = Path(output("rustc", "--print", "sysroot")) / "share/doc/rust"
    shutil.copyfile(rust / "COPYRIGHT-library.html", stage / "RUST-LIBRARY-NOTICES.html")
    print(f"Collected {len(texts)} distinct license texts for {TARGET}")


if __name__ == "__main__":
    collect(Path(sys.argv[1]))

"""Package a tested native release build with examples, docs and notices."""

import io
import json
from pathlib import Path
import subprocess
import tarfile


def output(*args):
    return subprocess.check_output(args, text=True).strip()


def notices(packages):
    texts = {}
    for package in packages:
        if not package["source"]:
            continue
        root = Path(package["manifest_path"]).parent
        name = f'{package["name"]} {package["version"]}'
        if "MIT" not in package["license"]:
            raise RuntimeError(f"Review the license of {name}")
        license_path = root / "LICENSE-MIT"
        if not license_path.exists():
            license_path = root / "LICENSE"
        texts.setdefault(license_path.read_text().strip(), []).append(name)
        if "Unicode-3.0" in package["license"]:
            texts.setdefault((root / "LICENSE-UNICODE").read_text().strip(), []).append(name)
    return "\n\n".join(", ".join(names) + "\n\n" + text for text, names in texts.items()) + "\n"


def main():
    host = next(line.split()[1] for line in output("rustc", "-vV").splitlines() if line.startswith("host:"))
    platform = {
        "aarch64-apple-darwin": "macos-arm64",
        "x86_64-unknown-linux-gnu": "linux-x86_64",
        "aarch64-unknown-linux-gnu": "linux-arm64",
    }[host]
    meta = json.loads(output("cargo", "metadata", "--locked", "--offline", "--format-version", "1", "--filter-platform", host))
    version = next(p["version"] for p in meta["packages"] if p["id"] == meta["resolve"]["root"])
    dest = Path(meta["target_directory"])
    exe = dest / "release" / "bloodpp"
    if output(str(exe), "--version") != f"bloodpp {version}":
        raise RuntimeError("Run cargo build --release --locked first")
    label = f"bloodpp-{version}-{platform}"
    archive = dest / f"{label}.tar.gz"

    def normalized(info):
        info.uid = info.gid = 0
        info.uname = info.gname = ""
        info.mode = 0o755 if info.name == f"{label}/bloodpp" else 0o644
        return info

    with tarfile.open(archive, "w:gz", format=tarfile.GNU_FORMAT) as tar:
        tar.add(exe, f"{label}/bloodpp", filter=normalized)
        for filename in output("git", "ls-files", "LICENSE", "CHANGELOG.md", "README*.md", "docs", "examples", "editors/vscode/README.md").splitlines():
            tar.add(filename, f"{label}/{filename}", filter=normalized)
        data = notices(meta["packages"]).encode("utf8")
        info = tarfile.TarInfo(f"{label}/THIRD-PARTY-NOTICES.txt")
        info.size = len(data)
        tar.addfile(normalized(info), io.BytesIO(data))
        rust_docs = Path(output("rustc", "--print", "sysroot")) / "share/doc/rust"
        for name in ("COPYRIGHT-library.html", "licenses/MIT.txt", "licenses/Apache-2.0.txt"):
            if (rust_docs / name).exists():
                tar.add(rust_docs / name, f"{label}/rust/{name}", filter=normalized)
    print(archive)


if __name__ == "__main__":
    main()

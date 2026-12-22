#!/usr/bin/env bash
# TASK16: кросс-сборка cnc-hmi под Windows x64 (статический CRT, x86-64)
# и подготовка дистрибутива dist/ для полевой поставки.
#
# Рецепт — рабочий пример omron_test/build_win.sh (TASK3):
#   RUSTFLAGS="-C target-feature=+crt-static -C target-cpu=x86-64" \
#       cargo xwin build --release --target x86_64-pc-windows-msvc
# crt-static — нет зависимости от VCRUNTIME140.dll; target-cpu=x86-64 —
# широкий базис процессоров HMI-ПК.
set -euo pipefail

cd "$(dirname "$0")"

# Релиз-сборка бинарника cnc-hmi под x86_64-pc-windows-msvc.
RUSTFLAGS="-C target-feature=+crt-static -C target-cpu=x86-64" \
    cargo xwin build --release --target x86_64-pc-windows-msvc -p cnc-hmi

EXE="target/x86_64-pc-windows-msvc/release/cnc-hmi.exe"
if [[ ! -f "$EXE" ]]; then
    echo "ERROR: $EXE not found after build" >&2
    exit 1
fi

# dist/ — содержимое полевой поставки (exe + assets рядом с ним:
# AssetPlugin ищет каталог assets относительно исполняемого файла).
mkdir -p dist/assets
cp "$EXE" dist/
cp crates/cnc-hmi/assets/cansa_main_1366x768.jpg dist/assets/
cp crates/cnc-hmi/assets/flag_tr_button19.bmp dist/assets/
if [[ -d crates/cnc-hmi/assets/fonts ]]; then
    cp -r crates/cnc-hmi/assets/fonts dist/assets/
fi
echo "dist/ prepared: cnc-hmi.exe + assets/"

# Список импортируемых DLL: убедимся в отсутствии MinGW и VCRUNTIME140.dll.
for objdump in llvm-objdump x86_64-w64-mingw32-objdump; do
    if command -v "$objdump" >/dev/null 2>&1; then
        echo "== Imported DLLs ($objdump) =="
        "$objdump" -p "$EXE" | grep "DLL Name" || echo "(none found)"
        break
    fi
done
if ! command -v llvm-objdump >/dev/null 2>&1 && ! command -v x86_64-w64-mingw32-objdump >/dev/null 2>&1; then
    echo "NOTE: llvm-objdump / x86_64-w64-mingw32-objdump not found; skipped DLL import check" >&2
fi

#!/usr/bin/env bash
# TASK16: полевой бандл cnc-hmi-field.zip (артефакт поставки на станок).
#
# Содержимое архива (папка cnc-hmi-field/):
#   - cnc-hmi.exe + assets/  — если бинарь найден (кросс-сборка build_win.sh);
#     assets/ включает assets/recipe (рецепты — если папка есть в крейте);
#   - CAPTURE.bat            — сетевой каптур pktmon (TASK18; как
#                             omron_test/CAPTURE_VB.bat: запуск от админа,
#                             nx102_capture.etl -> nx102_capture.pcapng);
#   - RUN_FIELD.bat          — лаунчер полевого запуска (TASK19):
#                             cnc-hmi.exe --field-write --field-log;
#   - INSTRUCTION_TECHNICIAN.md / _TR.md — инструкция техника (EN/TR,
#                             TASK19; сценарий: рецепт -> Makineye Yükle ->
#                             Otomatik -> физический Start, с каптуром);
#   - BUILD_ON_SITE.md       — вместо exe, если кросс-сборка недоступна
#     (fallback: инструкция сборки на месте);
#   - README.md              — docs/FIELD_README.md (флаги, режимы, журнал);
#   - FIELD_TEST_CHECKLIST.md;
#   - field_log.txt          — пустой (заполняется при запуске на месте).
#
# Использование:
#   scripts/field_bundle.sh [--out DIR] [--exe PATH] [--skip-build]
#     --out DIR      каталог для архива (дефолт <repo>/dist);
#     --exe PATH     явный путь к cnc-hmi.exe (иначе ищется в
#                    target/x86_64-pc-windows-msvc/release/);
#     --skip-build   не запускать build_win.sh при отсутствии exe.
#
# Всё пишется ТОЛЬКО в --out (системные пути не затрагиваются) — поэтому
# скрипт тестируется во временном каталоге (crates/cnc-hmi/tests/field_bundle.rs).
set -euo pipefail

REPO="$(cd "$(dirname "$0")/.." && pwd)"
OUT="$REPO/dist"
EXE_OVERRIDE=""
SKIP_BUILD=0

while [[ $# -gt 0 ]]; do
    case "$1" in
        --out)
            OUT="$2"
            shift 2
            ;;
        --exe)
            EXE_OVERRIDE="$2"
            shift 2
            ;;
        --skip-build)
            SKIP_BUILD=1
            shift
            ;;
        *)
            echo "Неизвестный аргумент: $1" >&2
            exit 2
            ;;
    esac
done

TARGET_EXE="$REPO/target/x86_64-pc-windows-msvc/release/cnc-hmi.exe"

# Этап сборки архива (только внутри --out).
STAGE="$OUT/field_stage"
rm -rf "$STAGE"
mkdir -p "$STAGE/cnc-hmi-field/assets"

# --- exe: явный путь -> целевой каталог -> сборка (если не --skip-build) ---
EXE=""
if [[ -n "$EXE_OVERRIDE" ]]; then
    EXE="$EXE_OVERRIDE"
elif [[ -f "$TARGET_EXE" ]]; then
    EXE="$TARGET_EXE"
fi
if [[ -z "$EXE" || ! -f "$EXE" ]] && [[ $SKIP_BUILD -eq 0 ]]; then
    echo "== exe не найден — запускаю build_win.sh (кросс-сборка) =="
    "$REPO/build_win.sh" || true
    if [[ -f "$TARGET_EXE" ]]; then
        EXE="$TARGET_EXE"
    fi
fi

if [[ -n "$EXE" && -f "$EXE" ]]; then
    cp "$EXE" "$STAGE/cnc-hmi-field/"
    cp "$REPO/crates/cnc-hmi/assets/cansa_main_1366x768.jpg" "$STAGE/cnc-hmi-field/assets/"
    cp "$REPO/crates/cnc-hmi/assets/flag_tr_button19.bmp" "$STAGE/cnc-hmi-field/assets/"
    echo "== в архиве: cnc-hmi.exe + assets/ =="
else
    # Fallback: бинаря нет — кладём инструкцию сборки на месте.
    cp "$REPO/docs/BUILD_ON_SITE.md" "$STAGE/cnc-hmi-field/"
    echo "WARNING: cnc-hmi.exe не найден — в архиве инструкция сборки на месте (BUILD_ON_SITE.md)" >&2
fi

# --- Документация + пустой полевой журнал -----------------------------------
cp "$REPO/docs/FIELD_README.md" "$STAGE/cnc-hmi-field/README.md"
cp "$REPO/docs/FIELD_TEST_CHECKLIST.md" "$STAGE/cnc-hmi-field/"
cp "$REPO/scripts/CAPTURE.bat" "$STAGE/cnc-hmi-field/CAPTURE.bat"
cp "$REPO/scripts/RUN_FIELD.bat" "$STAGE/cnc-hmi-field/RUN_FIELD.bat"
cp "$REPO/docs/INSTRUCTION_TECHNICIAN.md" "$STAGE/cnc-hmi-field/"
cp "$REPO/docs/INSTRUCTION_TECHNICIAN_TR.md" "$STAGE/cnc-hmi-field/"
: > "$STAGE/cnc-hmi-field/field_log.txt"

# --- Рецепты (TASK18): если папка recipes есть в крейте — кладём в бандл,
# чтобы полевой тестировавший мог сразу выбрать рецепт (default_recipe_dir
# находит assets/recipe рядом с exe).
if [[ -d "$REPO/crates/cnc-hmi/assets/recipe" ]]; then
    cp -r "$REPO/crates/cnc-hmi/assets/recipe" "$STAGE/cnc-hmi-field/assets/recipe"
    echo "== в архиве: recipes из assets/recipe =="
fi

# --- Архив ------------------------------------------------------------------
mkdir -p "$OUT"
rm -f "$OUT/cnc-hmi-field.zip"
(cd "$STAGE" && zip -qr "$OUT/cnc-hmi-field.zip" cnc-hmi-field)
rm -rf "$STAGE"

echo "Бандл готов: $OUT/cnc-hmi-field.zip"

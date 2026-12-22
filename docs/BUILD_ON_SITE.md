# Сборка cnc-hmi на месте (fallback)

Этот файл попадает в полевой архив **вместо** `cnc-hmi.exe`, когда
кросс-сборка под Windows на машине разработчика была недоступна. В нём —
инструкция по сборке приложения на месте (Windows x64).

## Вариант A: нативная сборка на Windows x64 (предпочтительный)

1. Установить **Visual Studio Build Tools 2022** (компонент «Desktop
   development with C++» / MSVC-компилятор + Windows SDK).
2. Установить **rustup**: https://rustup.rs — целевая тройка
   `x86_64-pc-windows-msvc` ставится по умолчанию.
3. Получить исходники проекта (git clone или архив репозитория `omron3h`).
4. В корне репозитория (где `Cargo.toml` с workspace):

   ```
   cargo build --release -p cnc-hmi
   ```

5. Бинарь: `target\release\cnc-hmi.exe`.
6. **Обязательно**: рядом с exe положить каталог `assets\` из
   `crates\cnc-hmi\assets\` (файлы `cansa_main_1366x768.jpg`,
   `flag_tr_button19.bmp`) — приложение ищет `assets/` рядом с исполняемым
   файлом (если не находит — fallback на каталог крейта, который на чужой
   машине не существует).
7. Шрифт интерфейса зашит в бинарь (`include_bytes!`) — отдельно ничего
   устанавливать не нужно.

## Вариант B: кросс-сборка с Linux-машины (рецепт dev-машины)

Требуется `cargo-xwin` + закэшированный MSVC SDK (`~/.cache/cargo-xwin`):

```
RUSTFLAGS="-C target-feature=+crt-static -C target-cpu=x86-64" \
    cargo xwin build --release --target x86_64-pc-windows-msvc -p cnc-hmi
```

Готовый рецепт — `build_win.sh` в корне репозитория (он же кладёт exe +
assets в `dist/` и печатает список импортируемых DLL через
`llvm-objdump`/`x86_64-w64-mingw32-objdump`).

## Про DLL

- Со статическим CRT (`-C target-feature=+crt-static`) exe **не требует**
  `VCRUNTIME140.dll` / `MSVCP140.dll` — импортируются только системные DLL
  Windows (`kernel32`, `ws2_32`, `user32`, `gdi32`, `dxgi`, …). Это
  проверено `llvm-objdump` для бинаря dev-машины (TASK16).
- Если собрано БЕЗ `crt-static` — на HMI-ПК нужен установленный
  «Microsoft Visual C++ Redistributable 2015-2022 x64».

## Проверка после сборки

```
cnc-hmi.exe --help
```

— справка с флагами (exit 0). Запуск без флагов — подключение к
`192.168.250.1:44818` в режиме READ-ONLY (дефолт, TASK16); для записей —
`--field-write` (каждая запись через модальное подтверждение).
Полевой журнал: `--field-log field_log.txt`.

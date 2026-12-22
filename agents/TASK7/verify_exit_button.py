#!/usr/bin/env python3
"""TASK7 финальная проверка (исправленная): запуск cnc-hmi, клик XTEST по
«Çıkış», штатное завершение процесса.

Кнопка Button1 «Çıkış»: клиентские координаты x=642, y=646, 314×64
→ центр (799, 678). Позиция окна — root.translate_coords(win, 0, 0)
(раньше был баг: win.translate_coords(root, 0, 0) даёт инверсию знака).
"""
import os
import subprocess
import sys
import time

from Xlib import X, display
from Xlib.ext import xtest  # noqa: F401  (регистрирует xtest_fake_input)

BIN = "/home/user1/rustprojects/omron3h/target/debug/cnc-hmi"
LOG = "/tmp/opencode/task7_final.log"
WINDOW_NAME = "cnc-hmi"

# Центр кнопки «Çıkış» в клиентских координатах (layout.rs).
BTN_CX, BTN_CY = 799.0, 678.0


def find_window(root, name):
    stack = [root]
    while stack:
        win = stack.pop()
        try:
            if win.get_wm_name() == name:
                return win
        except Exception:
            pass
        try:
            stack.extend(win.query_tree().children)
        except Exception:
            pass
    return None


def main():
    env = dict(os.environ, DISPLAY=":0")
    with open(LOG, "wb") as logf:
        proc = subprocess.Popen([BIN], env=env, stdout=logf, stderr=subprocess.STDOUT)
        print(f"app pid={proc.pid}, лог: {LOG}")
        d = display.Display()
        root = d.screen().root
        win = None
        for _ in range(60):
            time.sleep(0.5)
            win = find_window(root, WINDOW_NAME)
            if win:
                break
        if win is None:
            print("ОКНО НЕ НАЙДЕНО")
            proc.kill()
            return 1
        time.sleep(0.5)

        geo = win.get_geometry()
        pos = root.translate_coords(win, 0, 0)  # (0,0) окна в координатах root
        wx, wy = pos.x, pos.y
        print(f"окно 0x{win.id:x}: {geo.width}x{geo.height}, позиция root=({wx},{wy})")

        # Центр кнопки «Çıkış» в экранных координатах.
        sx, sy = int(wx + BTN_CX), int(wy + BTN_CY)
        print(f"цель клика (центр Button1): ({sx},{sy})")

        # Курсор в точку кнопки; проверяем попадание в окно приложения.
        ptr = root.query_pointer()
        d.warp_pointer(sx - ptr.root_x, sy - ptr.root_y)
        d.sync()
        time.sleep(0.4)
        ptr = root.query_pointer()
        over = ptr.child is not None and ptr.child.id == win.id
        print(f"курсор=({ptr.root_x},{ptr.root_y}), окно под курсором=0x{ptr.child.id:x}, "
              f"это окно приложения: {over}")
        if not over:
            print("КУРСОР НЕ НАД ОКНОМ ПРИЛОЖЕНИЯ")
            proc.kill()
            return 2

        # XTEST-клик: press + release.
        d.xtest_fake_input(X.ButtonPress, 1)
        d.sync()
        time.sleep(0.1)
        d.xtest_fake_input(X.ButtonRelease, 1)
        d.sync()
        d.close()

        # Ждём штатного завершения (до 15 с).
        try:
            rc = proc.wait(timeout=15)
            print(f"ПРОЦЕСС ЗАВЕРШЁН, код={rc}")
            ok = rc == 0
        except subprocess.TimeoutExpired:
            print("ПРОЦЕСС НЕ ЗАВЕРШИЛСЯ ЗА 15 С")
            proc.kill()
            ok = False
        with open(LOG, "r", errors="replace") as f:
            lines = f.read().splitlines()
        print("хвост лога приложения:")
        for line in lines[-3:]:
            print(f"  {line}")
        return 0 if ok else 3


if __name__ == "__main__":
    sys.exit(main())

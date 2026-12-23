# INSTRUCTION — Field test: CANSA pipe bender + cnc-hmi program

For the technician at the machine. Read everything once before you start.
Total time: about 15 minutes + bending time.

You will do 4 steps:

1. Start the program.
2. Choose a recipe and load it to the machine ("Makineye Yükle").
3. Switch the machine to automatic mode ("Otomatik").
4. Press the physical START BENDING button — the machine starts bending.

While you do this, the program writes a log file and a separate script
records the whole network conversation with the machine controller (PLC).
You send the files back afterwards (section 8).

---

## 0. SAFETY — read first

- The machine will BEND A REAL PIPE. Keep the bending zone clear.
- The EMERGENCY STOP button of the machine must be within your reach.
- Do not touch moving machine parts. Keep hands away during bending.
- Work only with the permission of the machine owner/operator.
- If anything feels wrong (noise, smell, wrong movement, alarm lamp):
  press EMERGENCY STOP, then do nothing else and send us the files (section 9).
- Do NOT try to "fix" anything by pressing buttons repeatedly.
  First the log, then the photo, then the message.

---

## 1. What is in the delivery folder

| File | What it is |
|------|------------|
| `cnc-hmi.exe` | the program (do not run it directly — use the launcher) |
| `RUN_FIELD.bat` | launcher: starts the program in the correct mode |
| `CAPTURE.bat` | network recorder (you run it FIRST, as Administrator) |
| `assets/` | program resources + recipes — DO NOT delete or move |
| `README.md` | program details (for reference) |
| `FIELD_TEST_CHECKLIST.md` | detailed checklist (for reference) |
| `field_log.txt` | created automatically when the program starts |

Move/copy the WHOLE folder (for example to a USB stick and back).
Do not move single files out of it.

---

## 2. Before you start (2 minutes)

1. The PC must be Windows 10 or 11 (64-bit) and connected to the machine
   network cable.
2. Check the network: Start menu → type `cmd` → press Enter → in the black
   window type: `ping 192.168.250.1` → press Enter.
   You must see replies like `Reply from 192.168.250.1 ...` with 0% loss.
   NO replies → STOP, take a photo of the window, send it to us (section 9).
3. You need Administrator rights on this PC (needed for CAPTURE.bat).
   If you don't know your password — ask the machine owner.

---

## 3. Step 0 — start the network recorder (BEFORE the program)

1. In the delivery folder: right-click `CAPTURE.bat` →
   **"Run as administrator"**.
2. A window appears and says the capture is running.
   DO NOT close this window until the very end (section 7, item 5).
3. If the capture window shows an error about Administrator rights —
   right-click again and choose "Run as administrator".
4. If the machine has a different IP address (ask the owner), first run
   `CAPTURE.bat <IP>` from an Administrator command window instead.

---

## 4. Step 1 — start the program

1. Double-click `RUN_FIELD.bat`.
2. Wait for the main window of the program to open.
3. Look at the connection indicator in the status bar: it must show
   **Connected** (green).
   Red / "no connection" while ping works → STOP, take a screenshot,
   send it to us (section 9).
4. The program automatically gives permission for the machine start
   (internal flag `StartEN_psw=1`). This is normal — you don't need to do
   anything. Do not close the program from now on.

---

## 5. Step 2 — choose the recipe and load it to the machine

1. On the main screen click **"Reçete Sayfası"** (Recipe page).
2. A list of recipes appears. Click one recipe to select it.
   (Recipes come from the `assets/recipe` folder of the delivery.)
3. Click **"Makineye Yükle"** (Load to machine) — the button at the bottom.
   - The button is inactive → the recipe is not selected or there is no
     connection. Select the recipe again / check step 1.
4. A confirmation window appears: it shows the recipe name and the number
   of lines. Check that it is the recipe you chose → click **"Yükle"**
   (Load).
5. Wait until the loading finishes. The program writes the recipe to the
   machine controller. This can take several seconds.
6. Success = the program reports the loading result without an error.
   Any error / red message → STOP, take a screenshot, send it to us.
   Do not repeat the loading more than once.

---

## 6. Step 3 — automatic mode

1. Click **"Menü"** (back to the main menu).
2. Click **"Otomatik Çalışma"** (Automatic operation).
3. On the automatic screen, click the button **"Otomatik"**.
4. A confirmation window appears (it writes the automatic step flag
   `Adim_Bukum=1`) → confirm (click the confirm button in the window).
5. Wait for the result: it must be written without an error.
6. Check on the machine panel/indicator: the machine must be in AUTOMATIC
   mode now. If not — STOP, send a photo of the panel + screenshot.

---

## 7. Step 4 — bending

1. Make sure the machine is ready: the owner/operator is nearby, the pipe
   is in place, the bending zone is clear.
2. Press the physical **START BENDING** button on the machine panel.
3. The machine starts bending the program you loaded.
   Watch and take a photo/video of the bending if possible.
4. Do NOT touch anything on the PC while the machine is bending.
   Keep the recorder window (CAPTURE) open the whole time.
5. When the part is finished (or after about 60 seconds): go to the CAPTURE
   window → press any key → wait for it to finish and say "Done!".
   A file `nx102_capture.pcapng` is created.
6. Close the program normally: main screen → **"Çıkış"**.
   Then you can close the CAPTURE window.

---

## 8. What you send back (everything in one folder/archive)

1. `field_log.txt` — and if there are files `field_log.txt.1`, `.2`, `.3` —
   send them all too.
2. `nx102_capture.pcapng` (if the conversion failed — send `nx102_capture.etl`
   and `env_info.txt`).
3. `env_info.txt` (created automatically by CAPTURE.bat).
4. Photo or video of the machine bending.
5. Photos of the screens (main screen, recipe page, automatic screen) —
   if possible.
6. A short note: what happened, at which step, what you clicked.

---

## 9. If something goes wrong

| Situation | What to do |
|-----------|------------|
| No connection (red indicator) while ping works | Do not press write buttons. Screenshot + send `field_log.txt`. Restart the program ONCE (RUN_FIELD.bat). If it repeats — STOP and send everything. |
| Recipe loading error | STOP. Do not repeat the loading. Screenshot of the error + send `field_log.txt`. |
| Machine does not bend after START BENDING | Do not press anything else. Photo of the machine panel + screenshot + `field_log.txt`. Send. |
| Machine bends the OLD program (not the one you loaded) | STOP. Photo + `field_log.txt`. Send. |
| Program closed / crashed | Send `field_log.txt` (the last lines show the last operation) + Windows version (`winver`). You may start it once more. |
| `field_log.txt` is missing | The program could not write the file: start it from the delivery folder (RUN_FIELD.bat) and check write permissions. |
| Black screen / asset error | The `assets/` folder is missing next to the exe — restore the whole folder from the archive. |
| CAPTURE.bat does not start | Administrator rights problem — right-click → "Run as administrator". If still no — send a photo of the error window. |

General rule: **first the log, then the photo, then the message.**
Never try to repair the exchange with repeated writes to the machine.

---

*Version: TASK19, 2026-12-23. Turkish version: INSTRUCTION_TECHNICIAN_TR.md.*

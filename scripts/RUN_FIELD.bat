@echo off
rem TASK19: field launcher for cnc-hmi (write mode + field log).
rem Double-click this file in the delivery folder.
rem Equivalent command:
rem   cnc-hmi.exe --field-write --field-log field_log.txt
rem NOTE: the network capture (CAPTURE.bat, run as Administrator) must be
rem started BEFORE this launcher. See INSTRUCTION_TECHNICIAN.md.
cd /d "%~dp0"
if not exist cnc-hmi.exe (
    echo ERROR: cnc-hmi.exe not found next to RUN_FIELD.bat.
    echo Restore the delivery folder from the archive as a whole.
    pause
    exit /b 1
)
cnc-hmi.exe --field-write --field-log field_log.txt
echo.
echo Application finished.
pause

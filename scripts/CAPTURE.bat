@echo off
rem TASK18: network capture of EtherNet/IP traffic (NX102 PLC) while the
rem NEW cnc-hmi HMI runs (recipe load -> start -> bending).
rem Same approach as omron_test/CAPTURE_VB.bat (TASK6B): pktmon -> etl -> pcapng.
rem Read-only diagnostics; requires Administrator rights.
rem
rem Usage:
rem   CAPTURE.bat            capture traffic to 192.168.250.1:44818 (default PLC)
rem   CAPTURE.bat 10.0.0.5   capture traffic to a different PLC IP
cd /d "%~dp0"

set "PLC_IP=%1"
if "%PLC_IP%"=="" set "PLC_IP=192.168.250.1"

rem --- System and network environment snapshot -> env_info.txt ---
echo Collecting environment info into env_info.txt ...
> env_info.txt (
    echo == version ==
    ver
    echo.
    echo == ipconfig /all ==
    ipconfig /all
    echo.
    echo == arp -a ==
    arp -a
    echo.
    echo == route print ==
    route print
)

rem --- Check Administrator privileges ---
net session >nul 2>&1
if errorlevel 1 (
    echo.
    echo ERROR: Administrator rights are required for network capture.
    echo Please right-click CAPTURE.bat and select "Run as administrator".
    echo.
    echo HATA: Ag yakalama icin yonetici izinleri gerekiyor.
    echo Lutfen CAPTURE.bat dosyasina sag tiklayip "Yonetici olarak calistir" secin.
    echo.
    echo Note: env_info.txt has already been created in this folder.
    goto end
)

rem --- pktmon available? -> preferred capture path ---
where pktmon >nul 2>nul
if errorlevel 1 goto netsh_fallback

echo Removing old pktmon filters (if any) ...
pktmon filter remove >nul 2>nul
pktmon filter add nx102 -i %PLC_IP% -p 44818
if errorlevel 1 (
    echo.
    echo ERROR: pktmon filter setup failed. Please send a photo of this window and env_info.txt.
    echo HATA: pktmon filtresi eklenemedi. Lutfen bu pencerenin fotografini ve env_info.txt dosyasini gonderin.
    pktmon filter remove >nul 2>nul
    goto end
)

echo Starting pktmon capture to nx102_capture.etl (PLC %PLC_IP%:44818) ...
pktmon start --capture --pkt-size 0 --file-name nx102_capture.etl
if errorlevel 1 (
    echo.
    echo ERROR: pktmon failed to start. Please send a photo of this window and env_info.txt.
    echo HATA: pktmon baslatilamadi. Lutfen bu pencerenin fotografini ve env_info.txt dosyasini gonderin.
    pktmon filter remove >nul 2>nul
    goto end
)

echo.
echo ============================================================
echo  CAPTURE IS RUNNING (PLC %PLC_IP%:44818).
echo.
echo  Field run procedure:
echo    1. Start cnc-hmi.exe --field-write --field-log field_log.txt
echo    2. Screen Recete: select recipe, press "Makineye Yukle", confirm.
echo    3. Press the physical START on the machine panel - machine bends.
echo    4. Keep this window running while the machine works (~60 s
echo       of real bending is enough), then come back and press any key.
echo.
echo  YAKALAMA BASLADI (PLC %PLC_IP%:44818).
echo.
echo  Alan calisma proseduru:
echo    1. cnc-hmi.exe --field-write --field-log field_log.txt baslatin.
echo    2. Recete ekrani: Recete secin, "Makineye Yukle"ye basin, onaylayin.
echo    3. Makine panelindeki FIZIKEL BAS'a basin - makine bukum yapar.
echo    4. Bu pencere makine calisirken acik kalsin (~60 saniye gercek
echo       bukme yeterli), sonra buraya donup herhangi bir tusa basin.
echo ============================================================
echo.
pause >nul

echo Stopping pktmon ...
pktmon stop

echo Converting nx102_capture.etl to nx102_capture.pcapng ...
pktmon etl2pcap nx102_capture.etl --out nx102_capture.pcapng

echo Cleaning up pktmon filter ...
pktmon filter remove >nul 2>nul

if exist nx102_capture.pcapng (
    echo Done! Please send env_info.txt, nx102_capture.pcapng and
    echo field_log.txt to Sergey.
    echo Tamamlandi! Lutfen env_info.txt, nx102_capture.pcapng ve
    echo field_log.txt dosyalarini Sergey'e gonderin.
) else (
    echo Done! pcapng conversion was skipped/failed. Please send
    echo env_info.txt, nx102_capture.etl and field_log.txt to Sergey.
    echo Tamamlandi! pcapng donusumu atlandi/basarisiz. Lutfen env_info.txt,
    echo nx102_capture.etl ve field_log.txt dosyalarini Sergey'e gonderin.
)
goto end

:netsh_fallback
rem --- Fallback: pktmon not present -> netsh trace ---
echo WARNING: pktmon not found, falling back to netsh trace ...
netsh trace start capture=yes IPv4.Address=%PLC_IP% tracefile="%~dp0nx102_capture.etl" overwrite=yes maxSize=100 report=disabled
if errorlevel 1 (
    echo.
    echo ERROR: netsh trace failed to start. Please send a photo of this window and env_info.txt.
    echo HATA: netsh trace baslatilamadi. Lutfen bu pencerenin fotografini ve env_info.txt dosyasini gonderin.
    goto end
)

echo.
echo ============================================================
echo  NETSH TRACE IS RUNNING (PLC %PLC_IP%).
echo  Follow the field run procedure above, then come back here
echo  and press any key to stop.
echo.
echo  NETSH TRACE CALISIYOR (PLC %PLC_IP%).
echo  Yukaridaki alan calisma proseduru izlenir, sonra buraya
echo  donup herhangi bir tusa basin.
echo ============================================================
echo.
pause >nul

echo Stopping netsh trace ...
netsh trace stop

echo Done! Please send env_info.txt, nx102_capture.etl and field_log.txt to Sergey.
echo Tamamlandi! Lutfen env_info.txt, nx102_capture.etl ve field_log.txt dosyalarini Sergey'e gonderin.

:end
pause
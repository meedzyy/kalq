@echo off
rem Starts Kalq on the garden example. Keep this file plain ASCII: Windows reads it with the
rem computer's own code page, and folder names with letters such as u-umlaut still work.
setlocal
title Kalq - leave this window open
pushd "%~dp0program" 2>nul || goto :nofolder
if not exist "kalq-studio.exe" goto :nofolder
if not exist "example-projects\garden\project.yaml" goto :nofolder
echo.
echo   ==============================================================
echo     KALQ is starting. Your web browser will open in a moment.
echo.
echo     LEAVE THIS WINDOW OPEN while you use Kalq.
echo     CLOSE THIS WINDOW when you want to stop Kalq.
echo   ==============================================================
echo.
echo   You will see a small example: how many kilos each vegetable
echo   in a made-up garden gave. Kalq does not need the internet.
echo.
rem KALQ_EXTRA_ARGS is empty for a person double-clicking; the tests set it.
"%~dp0program\kalq-studio.exe" --project "%~dp0program\example-projects\garden" %KALQ_EXTRA_ARGS%
set "KALQ_RC=%ERRORLEVEL%"
echo.
if "%KALQ_RC%"=="0" goto :stopped
echo   Kalq could not start or stopped with a problem (code %KALQ_RC%).
echo   Read the line above. If it says a port is in use, another copy of
echo   Kalq is probably still open: close its window and try again.
echo   If you cannot tell what is wrong, ask the person who gave you Kalq.
goto :done
:stopped
echo   Kalq has stopped. You can close this window.
goto :done
:nofolder
echo.
echo   Kalq cannot find its "program" folder.
echo   Please extract the whole zip file first (right-click it, Extract All),
echo   then open Start Kalq from the new Kalq folder.
:done
echo.
pause
popd 2>nul
endlocal

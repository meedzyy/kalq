@echo off
cd /d "%~dp0"
echo.
echo   Opening the Sales example in your web browser.
echo   LEAVE THIS WINDOW OPEN while you use Kalq.
echo   CLOSE THIS WINDOW when you want to stop Kalq.
echo.
"%~dp0kalq-studio.exe" --project "%~dp0..\example-projects\sales"
if errorlevel 1 pause

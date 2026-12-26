; An earlier Kalq that opens in the browser may be installed under the same name in Windows'
; list of apps. Installing over it would mix the two, so the installer says so and stops.
; The folder counts, not one program in it: a broken installation must be noticed too.
!define KALQ_BROWSER_VERSION "$LOCALAPPDATA\Programs\Kalq\*.*"
!define MUI_CUSTOMFUNCTION_GUIINIT KalqStopAtBrowserVersion

Function KalqStopAtBrowserVersion
  IfFileExists "${KALQ_BROWSER_VERSION}" 0 kalq_none
    MessageBox MB_OK|MB_ICONEXCLAMATION "An earlier Kalq, which opens in the browser, is installed on this computer.$\r$\n$\r$\nDid you save anything in it? Close it, then copy this folder to Documents, because removing the earlier Kalq deletes it:$\r$\n$LOCALAPPDATA\Programs\Kalq\program\example-projects$\r$\n$\r$\nThen remove the earlier Kalq (Settings > Apps > Installed apps > Kalq > Uninstall) and start this installer again.$\r$\n$\r$\nNothing was changed."
    Quit
  kalq_none:
FunctionEnd

; The same for a silent installation, which shows no window.
!macro NSIS_HOOK_PREINSTALL
  IfFileExists "${KALQ_BROWSER_VERSION}" 0 kalq_free
    SetErrorLevel 3
    Quit
  kalq_free:
!macroend

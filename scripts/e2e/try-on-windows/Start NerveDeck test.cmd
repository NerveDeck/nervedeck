@echo off
rem A NerveDeck of its own: its data is in the folder "data" next to this file, and the installed one keeps its own.
set "NERVEDECK_HOME=%~dp0data"
start "" "%~dp0nervedeck-app.exe"

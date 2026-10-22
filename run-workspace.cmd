@echo off
cd /d "C:\Users\PREM KUMAR\.local\share\opencode\worktree\9efa85\hermes-parity"
:retry
echo "=== workspace attempt ===" > test-workspace.txt
cargo test --workspace -j 1 >> test-workspace.txt 2>&1
findstr /C:"test result: FAILED" test-workspace.txt > nul && goto done
findstr /C:"error: test failed" test-workspace.txt > nul && goto done
findstr /C:"WS_DONE" test-workspace.txt > nul && goto done
echo "attempt did not finish; retrying" >> test-workspace.txt
timeout /t 30 /nobreak > nul
goto retry
:done
echo WS_DONE >> test-workspace.txt

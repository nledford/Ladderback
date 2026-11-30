# CodeRabbit Verify

CodeRabbit Verify has no repository configuration file, so these are pasted into the CodeRabbit app (#1825): the environment's **Setup script** field runs `bash .coderabbit/verify/setup.sh`, its **Startup script** field runs `bash .coderabbit/verify/startup.sh`, and the repository's Verify **Test instructions** field holds `test-instructions.md` as written. A change here takes effect once the environment is prepared again (setup) or at the next run (startup, which runs from the code under test).

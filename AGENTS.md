# Project instructions

每次修改后都要审查一下，除当前改动的需求外不能带来任何其他已有功能的副作用影响甚至破坏。

Keep React dependent on the service and runtime contracts, never on provider HTTP APIs or native process/file APIs. Keep credentials in the operating system credential store. Never log tokens, authorization headers, signed download URLs, or private keys.

After each implementation phase, run the affected checks, review the diff for regressions, and record actual results in docs/VALIDATION.md. Never represent fixture verification as a live provider deployment.

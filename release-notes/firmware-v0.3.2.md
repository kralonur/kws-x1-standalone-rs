The display now sends only the rows that changed. When just a reading or a small indicator changes, the rest of the screen stays in place.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.3.2/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.3.2/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.3.2/README.md)

## Performance and diagnostics

- Refreshes send pixels directly from the frame buffer instead of copying the frame first. The firmware also enables the flash read cache.
- **System → Button Gap** shows the longest delay between button checks over the last two seconds. A pause during startup or a settings save no longer masks later delays for the rest of the session.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 8 packaging tests, audited the firmware image and completed a flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
ec26cdd6f2aab287d90c7af7a129b7f57f76046a4163ff9a6c34dc90f80422d9
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/38195215417)

</details>

**Full changelog:** [v0.3.1 → v0.3.2](https://github.com/kralonur/kws-x1-standalone-rs/compare/firmware-v0.3.1...firmware-v0.3.2)

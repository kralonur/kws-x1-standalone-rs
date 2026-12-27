The first public firmware release turns the meter into a standalone USB Power Delivery monitor and trigger. Choose a power profile directly on the meter or listen to an existing connection without negotiating on its behalf.

[Download firmware](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.1.0/firmware.X1C) · [Checksums](https://github.com/kralonur/kws-x1-standalone-rs/releases/download/firmware-v0.1.0/SHA256SUMS) · [Documentation](https://github.com/kralonur/kws-x1-standalone-rs/blob/firmware-v0.1.0/README.md)

> **Before using the trigger**
>
> Disconnect the load before changing the requested voltage or running the 5 A test. The meter starts at 5 V each time it boots and does not restore the last requested voltage.

## Highlights

- See voltage, current, power, peak readings and the direction of current flow on the Overview.
- Request fixed USB PD profiles up to 20 V or adjust the voltage and current limit within a charger’s PPS offer.
- Read charger capabilities and cable e-marker information, or watch PD messages in passthrough mode.

## Working with USB PD

### Sink mode

The meter negotiates directly with the charger. **PD Profiles** lists fixed voltages, while **PPS** lets you preview and confirm a programmable request. The Charger page can display an Extended Power Range offer, but this version cannot request EPR or AVS voltages.

### Cable inspection

Hold **OK** on Cable at fixed 5 V to query an e-marker. When the meter is plugged directly into the charger, the Charger page offers a separate 5 A cable simulation. It shows what the charger would offer to a 5 A cable, not the rating of a physical cable.

### Passthrough mode

The charger and connected device negotiate with each other. The meter measures the connection and listens to PD traffic without transmitting or acknowledging messages.

## Display and settings

Brightness and rotation preferences survive a restart. The System page shows bus errors, display and button timing, stack use and the last reset cause.

<details>
<summary><strong>Validation and testing</strong></summary>

The release workflow passed 8 packaging tests, audited the firmware image and completed a flasher dry run.

**SHA-256 of `firmware.X1C`**

```text
c91fea6d9f92091defa9650044eeae821410446ccb189fd7e5f052227e8142fb
```

[Release workflow](https://github.com/kralonur/kws-x1-standalone-rs/actions/runs/38077646083)

</details>

**Full history:** [firmware-v0.1.0](https://github.com/kralonur/kws-x1-standalone-rs/commits/firmware-v0.1.0)

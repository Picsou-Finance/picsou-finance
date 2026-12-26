- **Revoking a remembered device now signs it out even when its "Remember me" cookie is gone.** A
  refresh token renewed without that cookie lost its link to the device, so it could be renewed
  after the device was revoked. This also happened on devices that use 2FA with "Remember me" but
  are not trusted: turning 2FA on or off now signs them out too, like every remembered device. An
  app access token can no longer be used to obtain the next one, a chain that also outlived the
  revocation. A session renewed without its link before this version is not tied to a device:
  change your password once after the update to end every older session.

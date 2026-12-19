---
name: hoop
description: Create and arrange design alternatives on a Hoop project canvas using the available Hoop tools.
---

# Creating frames in Hoop

Keep alternatives for the same review together in the intended project. Place them side by side with a consistent gap.

When creating a frame, prefer a short, descriptive `name` that tells reviewers what distinguishes the design, such as “Editorial grid” or “Full-bleed cover”. Use the user's wording when they supply a name.

Pass `name` alongside `x`, `y`, `width` and `height` in `CreateFrame`. Keep the returned frame ID for later operations.

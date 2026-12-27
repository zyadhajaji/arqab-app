---
slug: crumbledesk
title: Crumbledesk
category: products
status: now
monetization: 30 a month per bakery
refreshed: {{d-1}}
---
## What it is

An order desk for small bakeries. Cafés and regulars order bread for tomorrow, the bakery sees one list per oven, and labels print at five in the morning. 62 bakeries pay for it.

## Next 3 actions

1. Send the Flourwhisk Guild a group price for 40 shops. <!-- move:guild-price -->
2. Write the day-10 mail for bakeries on trial. <!-- move:trial-mail -->
3. Agent: Let a bakery copy last week's standing orders.

## Where I left off

The order cut-off hour is live. A test bakery closed at 16:00 and an order at 16:04 went to the day after, as it should.

## Open to-dos

- Standing orders skip bank holidays, but only in one country.
- The oven list has no print view on a phone.

## Current state

Live. 62 bakeries, 11 on trial. The slowest page is the oven list, 1.4 seconds with 300 orders.

## Key decisions

- Orders close at 16:00 for the next morning.
- Labels print from the browser, no app of our own.

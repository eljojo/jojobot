title: The push retry window is a setting
for: operators who send pushes to the operator
reach_for_it_when: a failed push is retried for longer or shorter than you want
miss: An operator does not know that the time for which a failed push is retried can be changed.

## What you can now do

`JOJOBOT_PUSH_RETRY_WINDOW_SECS` sets for how many seconds a failed push is retried before it is abandoned. It is 3600 when unset. A value that is not a positive number stops the start. A value of 0 also stops the start.

## Example

The operator sets `JOJOBOT_PUSH_RETRY_WINDOW_SECS` to 120. A push that keeps failing is abandoned after that window.

## What to do

Set the variable when one hour is not the window you want.

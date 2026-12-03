title: wrap_session closes the run and retires its key in one step
for: roles that end a session with wrap_session
reach_for_it_when: you wrap a session and wonder whether a second wrap is needed to finish it
miss: A bot that was told to wrap again after a failed close would repeat a wrap that has nothing left to finish.

## What you can now do

`wrap_session` closes the run and retires the run's key in one step. A wrap that lands has done both, and a wrap that does not land has done neither. A half-closed wrap is no longer a state a run can be in, so no answer offers a retry for one.

## Example

Marge calls `wrap_session` with a story. The answer says the run is wrapped, and the key Marge held opens nothing. Marge does not call `wrap_session` a second time to finish it.

## What to do

Call `wrap_session` once. Send the same call again only when the answer says the wrap did not land.

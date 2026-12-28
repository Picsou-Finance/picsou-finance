- **La Première Brique says sooner when an export fails.** On Docker and Kubernetes, a sync no longer
  waits 90 seconds for a file once the site has answered that it failed, or that there is nothing to
  export. If it says you have no loan while you do, the sync fails and your loans stay as they were.

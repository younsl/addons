/*
 * Argo CD UI extension for argocd-canary-gate.
 *
 * This file only renders. It cannot block a sync, and it does not try to: the
 * ValidatingAdmissionWebhook is what enforces the gate, on every path
 * (UI, CLI, REST, auto-sync). What the panel adds is knowing the verdict
 * before pressing Sync instead of reading it in an error toast afterwards.
 *
 * The verdict is not recomputed here. It comes from the same engine the
 * webhook uses, over the Argo CD proxy extension, so the panel and the denial
 * can never disagree.
 *
 * Argo CD serves extensions as plain scripts and exposes React on window, so
 * this is hand-written with React.createElement: no build step, no bundle.
 *
 * Layout is not freehand either. Argo CD renders a status panel extension with
 * no wrapper at all:
 *
 *   statusExtensions.map(e => createElement(e.component, {application, openFlyout}))
 *
 * The registered title is only a React key and the flyout heading, so the
 * component has to produce a whole panel item itself. Using Argo CD's own
 * classes is what keeps this tile the same shape as the SYNC STATUS and HEALTH
 * tiles beside it: the item is a flex column with a separator, the label is the
 * title, item-value is the large line, and item__row is a right-aligned key
 * beside an ellipsised value.
 */
((() => {
  const React = window.React;

  // Argo CD proxies /extensions/<name>/... to the configured backend. The name
  // is substituted when the gate writes this file out, which keeps it in step
  // with whatever the operator registered in argocd-cm.
  const GATE_URL = '/extensions/__EXTENSION_NAME__/api/v1/gate';

  const STATE = {
    LOADING: 'loading',
    READY: 'ready',
    ERROR: 'error',
  };

  // Argo CD's own status colours, taken from the constants its bundle uses for
  // the tiles beside this one.
  const TONES = {
    ok: '#18BE94',
    blocked: '#E96D76',
    warn: '#f4c030',
    muted: '#CCD6DD',
  };

  // The label metrics Argo CD applies to SYNC STATUS and LAST SYNC.
  const LABEL_STYLE = {
    display: 'flex',
    alignItems: 'flex-start',
    fontSize: '12px',
    fontWeight: 600,
    color: '#6D7F8B',
    minHeight: '18px',
  };

  // The rule first and the exceptions second, because that is the order the
  // reader needs them in. Long enough to answer why a sync is blocked and short
  // enough to finish reading while hovering.
  const HELP =
    'Blocks this sync while an Argo Rollouts update managed by this application is still in ' +
    'progress: paused at a step, mid traffic shift, or aborting back to stable. Only rollouts ' +
    'using a watched strategy count. An application with no in-flight rollout syncs freely.';

  // Argo CD's help tooltips are tippy v5 instances, and tippy is bundled rather
  // than exposed, so an extension cannot create one. What it can do is emit the
  // same DOM: the stylesheet is already on the page, so `tippy-popper` and
  // `tippy-tooltip light-theme` render identically to the tooltip on SYNC
  // STATUS. Only the positioning has to be done by hand.
  const TOOLTIP_MAX_WIDTH = 350;
  const TOOLTIP_MARGIN = 8;
  const TOOLTIP_HIDE_DELAY = 120;

  let activeTooltip = null;
  let hideTimer = null;

  function removeTooltip() {
    if (hideTimer) {
      window.clearTimeout(hideTimer);
      hideTimer = null;
    }
    if (activeTooltip) {
      activeTooltip.remove();
      activeTooltip = null;
      window.removeEventListener('scroll', removeTooltip, true);
      window.removeEventListener('resize', removeTooltip);
    }
  }

  function showTooltip(reference, text) {
    removeTooltip();

    const popper = document.createElement('div');
    popper.className = 'tippy-popper';
    popper.setAttribute('x-placement', 'bottom');
    popper.style.cssText =
      'position:absolute;z-index:9999;visibility:visible;transition-duration:0ms;' +
      'will-change:transform;top:0;left:0;';
    popper.innerHTML =
      '<div class="tippy-tooltip light-theme" data-state="visible" tabindex="-1" data-interactive="" ' +
      'data-arrow="" data-animation="fade" role="tooltip" data-placement="bottom" ' +
      'style="max-width:' + TOOLTIP_MAX_WIDTH + 'px;transition-duration:300ms;top:10px;left:0;">' +
      '<div class="tippy-arrow"></div>' +
      '<div class="tippy-content" data-state="visible" style="transition-duration:300ms;">' +
      '<div></div></div></div>';
    // textContent rather than markup, because the help copy is not HTML and
    // should never be treated as such.
    popper.querySelector('.tippy-content > div').textContent = text;
    document.body.appendChild(popper);

    // Measure after insertion, the way a popper library does, then place it
    // centred under the reference and nudged inside the viewport.
    const rect = reference.getBoundingClientRect();
    const width = popper.offsetWidth;
    const centre = rect.left + rect.width / 2;
    const maxLeft = window.innerWidth - width - TOOLTIP_MARGIN;
    const left = Math.max(TOOLTIP_MARGIN, Math.min(centre - width / 2, Math.max(TOOLTIP_MARGIN, maxLeft)));
    const top = rect.bottom + window.scrollY;
    popper.style.transform = 'translate3d(' + Math.round(left + window.scrollX) + 'px, ' + Math.round(top) + 'px, 0)';

    const arrow = popper.querySelector('.tippy-arrow');
    if (arrow) {
      arrow.style.left = Math.round(centre - left - 8) + 'px';
    }

    // Interactive, like Argo CD's own: moving onto the tooltip keeps it open.
    popper.addEventListener('mouseenter', () => {
      if (hideTimer) {
        window.clearTimeout(hideTimer);
        hideTimer = null;
      }
    });
    popper.addEventListener('mouseleave', removeTooltip);

    // A tooltip pinned to a stale position is worse than none.
    window.addEventListener('scroll', removeTooltip, true);
    window.addEventListener('resize', removeTooltip);

    activeTooltip = popper;
  }

  function scheduleHide() {
    if (hideTimer) {
      window.clearTimeout(hideTimer);
    }
    hideTimer = window.setTimeout(removeTooltip, TOOLTIP_HIDE_DELAY);
  }

  // Kept deliberately short. item-value renders at 2em, so a sentence here
  // would push the whole panel into a horizontal scroll. The icons are the
  // font-awesome classes Argo CD's own tiles use, so a check here is the same
  // check as on SYNC STATUS, and a paused canary carries the pause circle the
  // Suspended health state carries.
  const CODES = {
    Passed: {label: 'Ready', tone: 'ok', icon: 'fa fa-check-circle'},
    NoRollouts: {label: 'Not applicable', tone: 'muted', icon: 'fa fa-minus-circle'},
    Exempt: {label: 'Exempt', tone: 'muted', icon: 'fa fa-check-circle'},
    CanaryInProgress: {label: 'Canary running', tone: 'blocked', icon: 'fa fa-pause-circle'},
    LookupFailed: {label: 'Unknown', tone: 'warn', icon: 'fa fa-question-circle'},
  };

  // Keyed by the spec.strategy field names Argo Rollouts uses.
  const STRATEGIES = {
    canary: 'Canary',
    blueGreen: 'Blue-green',
  };

  // The update strategies of the built-in workloads, which the gate never
  // judges. They tell a rolling update apart from a Rollout it failed to find.
  const WORKLOAD_STRATEGIES = {
    RollingUpdate: 'Rolling update',
    Recreate: 'Recreate',
    OnDelete: 'On delete',
  };
  const WORKLOAD_KINDS = ['Deployment', 'StatefulSet', 'DaemonSet'];

  function strategyName(rollout) {
    return STRATEGIES[rollout.strategy] || rollout.strategy || 'Unknown';
  }

  function strategyNames(rollouts) {
    return Array.from(new Set(rollouts.map(strategyName))).join(', ');
  }

  // An update under a strategy the gate does not watch never blocks a sync.
  function isBlocking(rollout) {
    return rollout.watched && rollout.inProgress;
  }

  function entry(verdict) {
    return CODES[verdict.code] || null;
  }

  function tone(verdict) {
    const found = entry(verdict);
    if (!found) {
      return verdict.allowed ? 'ok' : 'blocked';
    }
    // A verdict the gate allowed is never painted as a block, even when its
    // code usually means one (warn mode reports the canary and lets it pass).
    if (verdict.allowed && found.tone === 'blocked') {
      return 'warn';
    }
    return found.tone;
  }

  // The verdict code says CanaryInProgress for every strategy, so the name of
  // what is running has to come from the Rollouts themselves.
  function baseLabel(verdict, found) {
    const rollouts = verdict.rollouts || [];
    if (verdict.code === 'NoRollouts' && rollouts.length > 0) {
      return 'Not watched';
    }
    if (verdict.code === 'CanaryInProgress') {
      const running = Array.from(new Set(rollouts.filter(isBlocking).map(strategyName)));
      if (running.length === 0) {
        return verdict.health || 'In progress';
      }
      return (running.length === 1 ? running[0] : 'Rollouts') + ' running';
    }
    return found.label;
  }

  function label(verdict) {
    const found = entry(verdict);
    if (!found) {
      return verdict.allowed ? 'Ready' : 'Blocked';
    }
    const base = baseLabel(verdict, found);
    if (verdict.allowed && found.tone === 'blocked') {
      return base + ' (warn)';
    }
    return base;
  }

  function icon(verdict) {
    const found = entry(verdict);
    if (!found) {
      return verdict.allowed ? 'fa fa-check-circle' : 'fa fa-times-circle';
    }
    return found.icon;
  }

  function stateOf(rollout) {
    if (rollout.aborted) {
      return 'aborting';
    }
    if (rollout.paused) {
      return rollout.step ? 'paused at ' + rollout.step : 'paused';
    }
    if (rollout.inProgress) {
      return rollout.step || 'in progress';
    }
    return 'settled';
  }

  // One line however many Rollouts there are. The flyout names each of them.
  function blockingState(rollouts) {
    return rollouts.length === 1 ? stateOf(rollouts[0]) : rollouts.length + ' rollouts in progress';
  }

  // Fixed keys rather than Rollout names, so the tile reads the same for every
  // application and a long name cannot wrap it.
  function rows(verdict) {
    const rollouts = verdict.rollouts || [];
    const blocking = rollouts.filter(isBlocking);
    const detail = (shown, state) =>
      (shown.length > 0 ? [['STRATEGY', strategyNames(shown)]] : []).concat([['STATE', state]]);

    // A verdict resting on health can differ from the Rollouts, because another
    // resource may be what is progressing. The tile then says what decided it.
    if (verdict.health && verdict.code !== 'LookupFailed') {
      const agrees = blocking.length > 0 || (verdict.code === 'Passed' && rollouts.length > 0);
      const state = blocking.length > 0 ? blockingState(blocking) : 'settled';
      return detail(blocking.length > 0 ? blocking : rollouts, agrees ? state : 'application is ' + verdict.health);
    }

    switch (verdict.code) {
      case 'CanaryInProgress':
        return detail(blocking, blockingState(blocking));
      case 'Passed':
        return detail(rollouts, 'settled');
      case 'NoRollouts':
        if (rollouts.length > 0) {
          return detail(rollouts, 'sync is not gated');
        }
        return (verdict.workloads ? [['STRATEGY', verdict.workloads]] : []).concat([['STATE', 'no rollouts to gate']]);
      case 'Exempt':
        return [['STATE', 'skip annotation is set']];
      case 'LookupFailed':
        return [['STATE', 'rollouts could not be read']];
      default:
        return [];
    }
  }

  // argocd-server does not add the application headers on the way through. It
  // reads them off the incoming request, uses them to authorize the call
  // against Argo CD RBAC, and only then proxies it. A request without them is
  // rejected with a plain text "Invalid headers", so the caller has to supply
  // them from the application it is rendering.
  function gateHeaders(application) {
    const metadata = (application && application.metadata) || {};
    const spec = (application && application.spec) || {};
    const namespace = metadata.namespace || 'argocd';
    const headers = {Accept: 'application/json'};
    if (metadata.name) {
      headers['Argocd-Application-Name'] = namespace + ':' + metadata.name;
    }
    if (spec.project) {
      headers['Argocd-Project-Name'] = spec.project;
    }
    return headers;
  }

  function argoCd(application, path, params) {
    const metadata = application.metadata || {};
    const query = new URLSearchParams({appNamespace: metadata.namespace || '', ...params});
    const url = '/api/v1/applications/' + encodeURIComponent(metadata.name) + '/' + path + '?' + query;
    return fetch(url).then(response => (response.ok ? response.json() : Promise.reject(response.status)));
  }

  function managed(application, group, kinds) {
    const resources = (application.status && application.status.resources) || [];
    return resources.filter(resource => resource.group === group && kinds.includes(resource.kind));
  }

  // The same reading of a Rollout the gate does in src/k8s/rollout.rs, for the
  // clusters the gate itself cannot reach.
  function rolloutFrom(manifest) {
    const metadata = manifest.metadata || {};
    const strategy = (manifest.spec && manifest.spec.strategy) || {};
    const status = manifest.status || {};
    const steps = (strategy.canary && strategy.canary.steps) || [];
    const pauses = status.pauseConditions || [];
    const aborted = status.abort === true;
    const splitting =
      Boolean(status.stableRS && status.currentPodHash) && status.stableRS !== status.currentPodHash;

    let since = '';
    if (aborted) {
      since = status.abortedAt;
    } else if (pauses.length > 0) {
      since = pauses.map(pause => pause.startTime || '').sort()[0];
    } else {
      since = (status.conditions || [])
        .filter(c => (c.type === 'Completed' || c.type === 'Paused') && c.status === 'False')
        .map(c => c.lastTransitionTime || '')
        .sort()
        .pop();
    }
    const inProgress = splitting || pauses.length > 0 || aborted;
    return {
      name: metadata.name,
      strategy: strategy.canary ? 'canary' : strategy.blueGreen ? 'blueGreen' : '',
      phase: status.phase || '',
      step:
        steps.length > 0 && Number.isInteger(status.currentStepIndex)
          ? 'step ' + status.currentStepIndex + '/' + steps.length
          : '',
      paused: pauses.length > 0,
      aborted,
      inProgress,
      watched: true,
      since: inProgress ? since : undefined,
    };
  }

  function workloadStrategy(item) {
    const spec = JSON.parse(item.liveState || item.targetState || '{}').spec || {};
    const type = (spec.strategy || spec.updateStrategy || {}).type || 'RollingUpdate';
    return WORKLOAD_STRATEGIES[type] || type;
  }

  // Fills in what the gate cannot know, asked from Argo CD with the permissions
  // of whoever is looking at the page. It only adds detail. The verdict stands
  // as the gate gave it, and without an answer the detail is left out.
  function describe(application, verdict) {
    if (verdict.health) {
      const reads = managed(application, 'argoproj.io', ['Rollout']).map(resource =>
        argoCd(application, 'resource', {
          namespace: resource.namespace || '',
          resourceName: resource.name,
          version: resource.version,
          group: resource.group,
          kind: resource.kind,
        }).then(found => rolloutFrom(JSON.parse(found.manifest))),
      );
      return Promise.all(reads)
        .then(rollouts => ({...verdict, rollouts}))
        .catch(() => verdict);
    }
    if (verdict.code === 'NoRollouts' && !(verdict.rollouts || []).length) {
      const kinds = Array.from(new Set(managed(application, 'apps', WORKLOAD_KINDS).map(r => r.kind)));
      return Promise.all(kinds.map(kind => argoCd(application, 'managed-resources', {group: 'apps', kind})))
        .then(lists => {
          const found = lists.flatMap(list => list.items || []).map(workloadStrategy);
          return {...verdict, workloads: Array.from(new Set(found)).join(', ')};
        })
        .catch(() => verdict);
    }
    return Promise.resolve(verdict);
  }

  function useGate(application) {
    const [state, setState] = React.useState({status: STATE.LOADING});
    const metadata = (application && application.metadata) || {};
    const key = (metadata.namespace || '') + '/' + (metadata.name || '');

    React.useEffect(() => {
      let cancelled = false;

      // Read the body as text first. The proxy answers with plain text on its
      // own errors, and parsing that as JSON turns a clear "Invalid headers"
      // into an unrelated SyntaxError.
      fetch(GATE_URL, {headers: gateHeaders(application)})
        .then(response => response.text().then(body => ({ok: response.ok, status: response.status, body})))
        .then(({ok, status, body}) => {
          if (cancelled) {
            return;
          }
          let parsed = null;
          try {
            parsed = JSON.parse(body);
          } catch (_) {
            parsed = null;
          }
          if (!ok) {
            const reason = (parsed && parsed.error) || (body || '').trim() || 'request failed';
            setState({status: STATE.ERROR, error: 'HTTP ' + status + ': ' + reason});
            return;
          }
          if (!parsed) {
            setState({
              status: STATE.ERROR,
              error: 'the gate answered with something that is not JSON: ' + (body || '').trim().slice(0, 200),
            });
            return;
          }
          return describe(application, parsed).then(verdict => {
            if (!cancelled) {
              setState({status: STATE.READY, verdict});
            }
          });
        })
        .catch(error => {
          if (!cancelled) {
            setState({status: STATE.ERROR, error: String(error)});
          }
        });

      return () => {
        cancelled = true;
      };
      // Refetch when the page moves to a different application.
    }, [key]);

    return state;
  }

  // One panel item, built out of the same classes Argo CD uses for the tiles on
  // either side of it.
  function Item(props) {
    const children = [
      // Argo CD builds its own tile labels this way: a flex label carrying the
      // title, then a smaller span holding the font-awesome help icon. The
      // tooltip component it uses is internal, so the hover text is emitted as
      // the same tippy DOM its stylesheet already covers.
      React.createElement(
        'label',
        {key: 'label', style: LABEL_STYLE},
        'CANARY GATE',
        React.createElement(
          'span',
          {key: 'help', style: {marginLeft: '5px'}},
          React.createElement(
            'span',
            {
              style: {fontSize: 'smaller'},
              onMouseEnter: event => showTooltip(event.currentTarget, HELP),
              onMouseLeave: scheduleHide,
            },
            ' ',
            React.createElement('i', {className: 'fa fa-question-circle help-tip'}),
          ),
        ),
      ),
      React.createElement(
        'div',
        {
          key: 'value',
          className: 'application-status-panel__item-value',
          style: {color: TONES[props.tone], cursor: props.onClick ? 'pointer' : undefined},
          onClick: props.onClick,
          title: props.hover || undefined,
        },
        // The icon inherits the tile colour, exactly how the check on SYNC
        // STATUS gets its green. The gap is an explicit margin because
        // item-value is a flex container, where a whitespace text node
        // between children does not render as a reliable space.
        props.icon
          ? React.createElement('i', {
              key: 'icon',
              className: props.icon,
              style: {marginRight: '5px'},
            })
          : null,
        props.value,
      ),
    ];

    (props.rows || []).forEach((row, index) => {
      children.push(
        React.createElement(
          'div',
          {key: 'row-' + index, className: 'application-status-panel__item__row'},
          React.createElement('div', null, row[0]),
          // The class already handles nowrap and the ellipsis, so a long value
          // truncates instead of widening the panel.
          React.createElement('div', {title: row[1]}, row[1]),
        ),
      );
    });

    return React.createElement('div', {className: 'application-status-panel__item'}, children);
  }

  // The two largest units, so the value stays readable at any age.
  function duration(since) {
    const started = Date.parse(since || '');
    if (Number.isNaN(started)) {
      return '-';
    }
    const total = Math.max(0, Math.floor((Date.now() - started) / 1000));
    const parts = [
      [Math.floor(total / 86400), 'd'],
      [Math.floor(total / 3600) % 24, 'h'],
      [Math.floor(total / 60) % 60, 'm'],
      [total % 60, 's'],
    ];
    const first = parts.findIndex(part => part[0] > 0);
    if (first === -1) {
      return '0s';
    }
    return parts
      .slice(first, first + 2)
      .filter(part => part[0] > 0)
      .map(part => part.join(''))
      .join(' ');
  }

  const flyoutStyles = {
    body: {padding: '16px', display: 'flex', flexDirection: 'column', gap: '14px'},
    heading: {fontSize: '13px', fontWeight: 600, textTransform: 'uppercase', letterSpacing: '0.04em'},
    text: {fontSize: '13px', lineHeight: 1.5},
    warning: {fontSize: '13px', lineHeight: 1.5, color: '#b07503'},
    table: {borderCollapse: 'collapse', fontSize: '12px', width: '100%'},
    th: {textAlign: 'left', padding: '4px 10px 4px 0', fontWeight: 600, whiteSpace: 'nowrap'},
    cell: {padding: '4px 10px 4px 0', whiteSpace: 'nowrap', fontFamily: 'monospace'},
    hint: {fontSize: '12px', opacity: 0.75},
  };

  function stateColour(rollout) {
    if (!rollout.watched) {
      return undefined;
    }
    return rollout.inProgress ? TONES.blocked : TONES.ok;
  }

  function RolloutTable(props) {
    const rollouts = props.rollouts || [];
    if (rollouts.length === 0) {
      return null;
    }
    return React.createElement(
      'div',
      null,
      React.createElement('div', {style: flyoutStyles.heading}, 'Rollouts'),
      React.createElement(
        'table',
        {style: flyoutStyles.table},
        React.createElement(
          'thead',
          null,
          React.createElement(
            'tr',
            null,
            React.createElement('th', {style: flyoutStyles.th}, 'Rollout'),
            React.createElement('th', {style: flyoutStyles.th}, 'Strategy'),
            React.createElement('th', {style: flyoutStyles.th}, 'Watched'),
            React.createElement('th', {style: flyoutStyles.th}, 'Phase'),
            React.createElement('th', {style: flyoutStyles.th}, 'State'),
            React.createElement('th', {style: flyoutStyles.th}, 'Duration'),
          ),
        ),
        React.createElement(
          'tbody',
          null,
          rollouts.map((rollout, index) =>
            React.createElement(
              'tr',
              {key: index},
              React.createElement('td', {style: flyoutStyles.cell}, rollout.name),
              React.createElement('td', {style: flyoutStyles.cell}, strategyName(rollout)),
              React.createElement('td', {style: flyoutStyles.cell}, rollout.watched ? 'yes' : 'no'),
              React.createElement('td', {style: flyoutStyles.cell}, rollout.phase || 'Unknown'),
              React.createElement(
                'td',
                {style: {...flyoutStyles.cell, color: stateColour(rollout)}},
                stateOf(rollout),
              ),
              React.createElement('td', {style: flyoutStyles.cell}, duration(rollout.since)),
            ),
          ),
        ),
      ),
    );
  }

  // Everything the tile has no room for. Argo CD renders this in its own panel,
  // so ordinary block layout is fine here.
  function CanaryGateFlyout(props) {
    const state = useGate(props && props.application);

    if (state.status === STATE.LOADING) {
      return React.createElement('div', {style: flyoutStyles.body}, 'Checking the canary gate...');
    }
    if (state.status === STATE.ERROR) {
      return React.createElement(
        'div',
        {style: flyoutStyles.body},
        React.createElement('div', {style: flyoutStyles.heading}, 'Gate unavailable'),
        React.createElement('div', {style: flyoutStyles.text}, state.error),
        React.createElement(
          'div',
          {style: flyoutStyles.hint},
          'A 400 about headers means the request reached the proxy without them. A 404 means the extension is not registered in argocd-cm. A 403 means Argo CD RBAC does not allow invoking it.',
        ),
      );
    }

    const verdict = state.verdict || {};
    return React.createElement(
      'div',
      {style: flyoutStyles.body},
      React.createElement('div', {style: flyoutStyles.heading}, label(verdict)),
      React.createElement('div', {style: flyoutStyles.text}, verdict.message || ''),
      (verdict.warnings || []).map((warning, index) =>
        React.createElement('div', {key: index, style: flyoutStyles.warning}, warning),
      ),
      React.createElement(RolloutTable, {rollouts: verdict.rollouts}),
    );
  }

  function CanaryGatePanel(props) {
    const state = useGate(props && props.application);
    // Argo CD passes openFlyout when a flyout component was registered. Guard
    // it so an older server that ignores the fourth argument still renders.
    const openFlyout = typeof props.openFlyout === 'function' ? props.openFlyout : undefined;

    if (state.status === STATE.LOADING) {
      return React.createElement(Item, {
        tone: 'muted',
        value: 'Checking',
        icon: 'fa fa-circle-notch fa-spin',
      });
    }

    if (state.status === STATE.ERROR) {
      // A misconfigured extension has to be visible. A blank tile reads as
      // "nothing to worry about", which is the wrong thing to imply.
      return React.createElement(Item, {
        tone: 'warn',
        value: 'Unavailable',
        icon: 'fa fa-exclamation-triangle',
        rows: [['ERROR', state.error]],
        hover: state.error,
        onClick: openFlyout,
      });
    }

    const verdict = state.verdict || {};
    return React.createElement(Item, {
      tone: tone(verdict),
      value: label(verdict),
      icon: icon(verdict),
      rows: rows(verdict),
      hover: verdict.message,
      onClick: openFlyout,
    });
  }

  // The fourth argument is the flyout. The registered title is the React key
  // and the flyout heading, not the tile label, which is why the component
  // renders its own.
  window.extensionsAPI.registerStatusPanelExtension(
    CanaryGatePanel,
    'Canary Gate',
    'canary.gate',
    CanaryGateFlyout,
  );
})());

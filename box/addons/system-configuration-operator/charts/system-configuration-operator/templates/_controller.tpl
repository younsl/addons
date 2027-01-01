{{- define "system-configuration-operator.controllerDeployment" -}}
{{- $root := .root }}
{{- with .values }}
{{- if and (gt (int .replicaCount) 1) (not $root.Values.leaderElection.enabled) }}
{{- fail "replicaCount above 1 requires leaderElection.enabled, or every replica acts at once" }}
{{- end }}
apiVersion: apps/v1
kind: Deployment
metadata:
  name: {{ $.name }}
  namespace: {{ $root.Release.Namespace }}
  labels:
    {{- include "system-configuration-operator.labels" $root | nindent 4 }}
spec:
  replicas: {{ .replicaCount }}
  revisionHistoryLimit: {{ $root.Values.revisionHistoryLimit }}
  selector:
    matchLabels:
      {{- include $.selectorLabels $root | nindent 6 }}
  template:
    metadata:
      labels:
        {{- include $.selectorLabels $root | nindent 8 }}
      {{- if or $.storage .podAnnotations }}
      annotations:
        {{- if $.storage }}
        system-configuration-operator.sh/storage-config-checksum: {{ include (print $root.Template.BasePath "/storage-controller/configmap.yaml") $root | sha256sum }}
        {{- end }}
        {{- with .podAnnotations }}
        {{- toYaml . | nindent 8 }}
        {{- end }}
      {{- end }}
    spec:
      serviceAccountName: {{ $.serviceAccountName }}
      {{- with .priorityClassName }}
      priorityClassName: {{ . }}
      {{- end }}
      {{- with .dnsPolicy }}
      dnsPolicy: {{ . }}
      {{- end }}
      {{- with .dnsConfig }}
      dnsConfig:
        {{- toYaml . | nindent 8 }}
      {{- end }}
      {{- with $root.Values.imagePullSecrets }}
      imagePullSecrets:
        {{- toYaml . | nindent 8 }}
      {{- end }}
      containers:
        - name: controller
          image: {{ include "system-configuration-operator.image" (dict "root" $root "image" .image) | quote }}
          imagePullPolicy: {{ .image.pullPolicy }}
          {{- with .extraEnvFrom }}
          envFrom:
            {{- toYaml . | nindent 12 }}
          {{- end }}
          env:
            - name: LOG_LEVEL
              value: {{ $root.Values.logging.level | quote }}
            - name: LOG_FORMAT
              value: {{ $root.Values.logging.format | quote }}
            {{- if not $.storage }}
            - name: AGENT_TEMPLATE
              value: {{ include "system-configuration-operator.agentTemplateName" $root }}
            {{- end }}
            - name: POD_NAMESPACE
              valueFrom:
                fieldRef:
                  apiVersion: v1
                  fieldPath: metadata.namespace
            - name: POD_NAME
              valueFrom:
                fieldRef:
                  apiVersion: v1
                  fieldPath: metadata.name
            - name: LEADER_ELECTION
              value: {{ $root.Values.leaderElection.enabled | quote }}
            {{- if $root.Values.leaderElection.enabled }}
            - name: LEADER_ELECTION_LEASE_NAME
              value: {{ $.name }}
            - name: LEADER_ELECTION_LEASE_DURATION_SECONDS
              value: {{ $root.Values.leaderElection.leaseDurationSeconds | quote }}
            - name: LEADER_ELECTION_RENEW_DEADLINE_SECONDS
              value: {{ $root.Values.leaderElection.renewDeadlineSeconds | quote }}
            - name: LEADER_ELECTION_RETRY_PERIOD_SECONDS
              value: {{ $root.Values.leaderElection.retryPeriodSeconds | quote }}
            {{- end }}
            {{- if $.storage }}
            - name: CONTROLLERS
              value: {{ join "," (without $root.Values.controllers "node-configuration") | quote }}
            - name: STORAGE_CONFIG_FILE
              value: /etc/system-configuration-operator/storage.yaml
            - name: POD_UID
              valueFrom:
                fieldRef:
                  apiVersion: v1
                  fieldPath: metadata.uid
            {{- with $root.Values.storage.grafanaAnnotation }}
            {{- if .enabled }}
            - name: GRAFANA_API_TOKEN
              valueFrom:
                secretKeyRef:
                  name: {{ .existingSecret | default (printf "%s-grafana-annotation" (include "system-configuration-operator.fullname" $root)) }}
                  key: {{ .existingSecretKey }}
            {{- end }}
            {{- end }}
            {{- end }}
            {{- with .extraEnv }}
            {{- toYaml . | nindent 12 }}
            {{- end }}
          ports:
            - name: http
              containerPort: 8080
              protocol: TCP
          livenessProbe:
            httpGet:
              path: /healthz
              port: http
            periodSeconds: 10
          readinessProbe:
            httpGet:
              path: /readyz
              port: http
            periodSeconds: 10
          resources:
            {{- toYaml .resources | nindent 12 }}
          securityContext:
            {{- toYaml .securityContext | nindent 12 }}
          {{- if $.storage }}
          volumeMounts:
            - name: storage-config
              mountPath: /etc/system-configuration-operator
              readOnly: true
      volumes:
        - name: storage-config
          configMap:
            name: {{ include "system-configuration-operator.storageName" $root }}
          {{- end }}
      {{- with .nodeSelector }}
      nodeSelector:
        {{- toYaml . | nindent 8 }}
      {{- end }}
      {{- with .affinity }}
      affinity:
        {{- toYaml . | nindent 8 }}
      {{- end }}
      {{- with .topologySpreadConstraints }}
      topologySpreadConstraints:
        {{- toYaml . | nindent 8 }}
      {{- end }}
      {{- with .tolerations }}
      tolerations:
        {{- toYaml . | nindent 8 }}
      {{- end }}
      {{- with .extraPodSpec }}
      {{- toYaml . | nindent 6 }}
      {{- end }}
{{- end }}
{{- end }}

{{- define "system-configuration-operator.controllerPodDisruptionBudget" -}}
apiVersion: policy/v1
kind: PodDisruptionBudget
metadata:
  name: {{ .name }}
  namespace: {{ .root.Release.Namespace }}
  labels:
    {{- include "system-configuration-operator.labels" .root | nindent 4 }}
spec:
  {{- if and (not (kindIs "invalid" .values.minAvailable)) (ne (toString .values.minAvailable) "") }}
  minAvailable: {{ .values.minAvailable }}
  {{- else }}
  maxUnavailable: {{ .values.maxUnavailable }}
  {{- end }}
  {{- with .values.unhealthyPodEvictionPolicy }}
  unhealthyPodEvictionPolicy: {{ . }}
  {{- end }}
  selector:
    matchLabels:
      {{- include .selectorLabels .root | nindent 6 }}
{{- end }}

{{- define "system-configuration-operator.controllerPodMonitor" -}}
apiVersion: monitoring.coreos.com/v1
kind: PodMonitor
metadata:
  name: {{ .name }}
  namespace: {{ .root.Release.Namespace }}
  labels:
    {{- include "system-configuration-operator.labels" .root | nindent 4 }}
    {{- with .values.additionalLabels }}
    {{- toYaml . | nindent 4 }}
    {{- end }}
spec:
  namespaceSelector:
    matchNames:
      - {{ .root.Release.Namespace }}
  selector:
    matchLabels:
      {{- include .selectorLabels .root | nindent 6 }}
  podMetricsEndpoints:
    - port: http
      path: /metrics
      {{- with .values.interval }}
      interval: {{ . }}
      {{- end }}
      {{- with .values.scrapeTimeout }}
      scrapeTimeout: {{ . }}
      {{- end }}
      {{- with .values.relabelings }}
      relabelings:
        {{- toYaml . | nindent 8 }}
      {{- end }}
      {{- with .values.metricRelabelings }}
      metricRelabelings:
        {{- toYaml . | nindent 8 }}
      {{- end }}
{{- end }}

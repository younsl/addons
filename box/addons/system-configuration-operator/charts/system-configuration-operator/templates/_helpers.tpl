{{- define "system-configuration-operator.name" -}}
{{- default .Chart.Name .Values.nameOverride | trunc 63 | trimSuffix "-" }}
{{- end }}

{{- define "system-configuration-operator.fullname" -}}
{{- if .Values.fullnameOverride }}
{{- .Values.fullnameOverride | trunc 63 | trimSuffix "-" }}
{{- else }}
{{- $name := default .Chart.Name .Values.nameOverride }}
{{- if contains $name .Release.Name }}
{{- .Release.Name | trunc 63 | trimSuffix "-" }}
{{- else }}
{{- printf "%s-%s" .Release.Name $name | trunc 63 | trimSuffix "-" }}
{{- end }}
{{- end }}
{{- end }}

{{- define "system-configuration-operator.labels" -}}
helm.sh/chart: {{ printf "%s-%s" .Chart.Name .Chart.Version | replace "+" "_" | trunc 63 | trimSuffix "-" }}
app.kubernetes.io/name: {{ include "system-configuration-operator.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
app.kubernetes.io/version: {{ .Chart.AppVersion | quote }}
app.kubernetes.io/managed-by: {{ .Release.Service }}
{{- end }}

{{- define "system-configuration-operator.selectorLabels" -}}
app.kubernetes.io/name: {{ include "system-configuration-operator.name" . }}
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end }}

{{- define "system-configuration-operator.serviceAccountName" -}}
{{- if .Values.serviceAccount.create }}
{{- default (include "system-configuration-operator.fullname" .) .Values.serviceAccount.name }}
{{- else }}
{{- default "default" .Values.serviceAccount.name }}
{{- end }}
{{- end }}

{{- define "system-configuration-operator.nodeConfigurationEnabled" -}}
{{- if has "node-configuration" .Values.controllers }}true{{ end }}
{{- end }}

{{- define "system-configuration-operator.storageEnabled" -}}
{{- if without .Values.controllers "node-configuration" }}true{{ end }}
{{- end }}

{{- define "system-configuration-operator.orphanPvcCleanupEnabled" -}}
{{- if and (has "unused-volume-scan" .Values.controllers) .Values.storage.orphanPvcCleanup.enabled }}true{{ end }}
{{- end }}

{{- define "system-configuration-operator.storageName" -}}
{{- printf "%s-storage" (include "system-configuration-operator.fullname" . | trunc 55 | trimSuffix "-") }}
{{- end }}

{{- define "system-configuration-operator.storageSelectorLabels" -}}
app.kubernetes.io/name: {{ include "system-configuration-operator.name" . }}-storage
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end }}

{{- define "system-configuration-operator.storageServiceAccountName" -}}
{{- if .Values.storageController.serviceAccount.create }}
{{- default (include "system-configuration-operator.storageName" .) .Values.storageController.serviceAccount.name }}
{{- else }}
{{- default "default" .Values.storageController.serviceAccount.name }}
{{- end }}
{{- end }}

{{- define "system-configuration-operator.image" -}}
{{- $registry := .Values.image.registry | trimSuffix "/" -}}
{{- $tag := .Values.image.tag | default .Chart.AppVersion -}}
{{- if $registry -}}
{{- printf "%s/%s:%s" $registry .Values.image.repository $tag -}}
{{- else -}}
{{- printf "%s:%s" .Values.image.repository $tag -}}
{{- end -}}
{{- with .Values.image.digest -}}
@{{ . }}
{{- end -}}
{{- end -}}

{{- define "system-configuration-operator.agentImage" -}}
{{- $registry := .Values.agent.image.registry | trimSuffix "/" -}}
{{- $tag := .Values.agent.image.tag | default .Chart.AppVersion -}}
{{- if $registry -}}
{{- printf "%s/%s:%s" $registry .Values.agent.image.repository $tag -}}
{{- else -}}
{{- printf "%s:%s" .Values.agent.image.repository $tag -}}
{{- end -}}
{{- with .Values.agent.image.digest -}}
@{{ . }}
{{- end -}}
{{- end -}}

{{- define "system-configuration-operator.agentName" -}}
{{- printf "%s-agent" (include "system-configuration-operator.fullname" .) | trunc 63 | trimSuffix "-" }}
{{- end }}

{{- define "system-configuration-operator.agentSelectorLabels" -}}
app.kubernetes.io/name: {{ include "system-configuration-operator.name" . }}-agent
app.kubernetes.io/instance: {{ .Release.Name }}
{{- end }}

{{- define "system-configuration-operator.agentServiceAccountName" -}}
{{- if .Values.agent.serviceAccount.create }}
{{- default (include "system-configuration-operator.agentName" .) .Values.agent.serviceAccount.name }}
{{- else }}
{{- default "default" .Values.agent.serviceAccount.name }}
{{- end }}
{{- end }}

{{- define "system-configuration-operator.agentTemplateName" -}}
{{- printf "%s-agent-template" (include "system-configuration-operator.fullname" .) | trunc 63 | trimSuffix "-" }}
{{- end }}

{{- define "system-configuration-operator.agentDaemonSet" -}}
apiVersion: apps/v1
kind: DaemonSet
metadata:
  name: {{ include "system-configuration-operator.agentName" . }}
  namespace: {{ .Release.Namespace }}
  labels:
    {{- include "system-configuration-operator.labels" . | nindent 4 }}
spec:
  revisionHistoryLimit: {{ .Values.revisionHistoryLimit }}
  selector:
    matchLabels:
      {{- include "system-configuration-operator.agentSelectorLabels" . | nindent 6 }}
  {{- with .Values.agent.updateStrategy }}
  updateStrategy:
    {{- toYaml . | nindent 4 }}
  {{- end }}
  template:
    metadata:
      labels:
        {{- include "system-configuration-operator.agentSelectorLabels" . | nindent 8 }}
      {{- with .Values.agent.podAnnotations }}
      annotations:
        {{- toYaml . | nindent 8 }}
      {{- end }}
    spec:
      serviceAccountName: {{ include "system-configuration-operator.agentServiceAccountName" . }}
      {{- with .Values.agent.priorityClassName }}
      priorityClassName: {{ . }}
      {{- end }}
      {{- with .Values.agent.dnsPolicy }}
      dnsPolicy: {{ . }}
      {{- end }}
      {{- with .Values.agent.dnsConfig }}
      dnsConfig:
        {{- toYaml . | nindent 8 }}
      {{- end }}
      {{- with .Values.imagePullSecrets }}
      imagePullSecrets:
        {{- toYaml . | nindent 8 }}
      {{- end }}
      containers:
        - name: agent
          image: {{ include "system-configuration-operator.agentImage" . | quote }}
          imagePullPolicy: {{ .Values.agent.image.pullPolicy }}
          env:
            - name: LOG_LEVEL
              value: {{ .Values.logging.level | quote }}
            - name: LOG_FORMAT
              value: {{ .Values.logging.format | quote }}
            - name: HOST_ROOT
              value: /host
            - name: ALLOW_SCRIPTS
              value: {{ .Values.agent.allowScripts | quote }}
            - name: NODE_NAME
              valueFrom:
                fieldRef:
                  apiVersion: v1
                  fieldPath: spec.nodeName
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
            {{- toYaml .Values.agent.resources | nindent 12 }}
          {{- with .Values.agent.resizePolicy }}
          resizePolicy:
            {{- toYaml . | nindent 12 }}
          {{- end }}
          securityContext:
            {{- if .Values.agent.allowScripts }}
            runAsUser: 0
            runAsGroup: 0
            privileged: true
            readOnlyRootFilesystem: true
            {{- else }}
            {{- toYaml .Values.agent.securityContext | nindent 12 }}
            {{- end }}
          volumeMounts:
            - name: host-root
              mountPath: /host
              mountPropagation: HostToContainer
      {{- if .Values.agent.allowScripts }}
      hostPID: true
      {{- end }}
      volumes:
        - name: host-root
          hostPath:
            path: /
            type: Directory
      {{- with .Values.agent.nodeSelector }}
      nodeSelector:
        {{- toYaml . | nindent 8 }}
      {{- end }}
      {{- with .Values.agent.affinity }}
      affinity:
        {{- toYaml . | nindent 8 }}
      {{- end }}
      {{- with .Values.agent.tolerations }}
      tolerations:
        {{- toYaml . | nindent 8 }}
      {{- end }}
      {{- with .Values.agent.extraPodSpec }}
      {{- toYaml . | nindent 6 }}
      {{- end }}
{{- end }}

{{- define "system-configuration-operator.agentPodMonitor" -}}
apiVersion: monitoring.coreos.com/v1
kind: PodMonitor
metadata:
  name: {{ include "system-configuration-operator.agentName" . }}
  namespace: {{ .Release.Namespace }}
  labels:
    {{- include "system-configuration-operator.labels" . | nindent 4 }}
    {{- with .Values.agent.podMonitor.additionalLabels }}
    {{- toYaml . | nindent 4 }}
    {{- end }}
spec:
  namespaceSelector:
    matchNames:
      - {{ .Release.Namespace }}
  selector:
    matchLabels:
      {{- include "system-configuration-operator.agentSelectorLabels" . | nindent 6 }}
  podMetricsEndpoints:
    - port: http
      path: /metrics
      {{- with .Values.agent.podMonitor.interval }}
      interval: {{ . }}
      {{- end }}
      {{- with .Values.agent.podMonitor.scrapeTimeout }}
      scrapeTimeout: {{ . }}
      {{- end }}
      {{- with .Values.agent.podMonitor.relabelings }}
      relabelings:
        {{- toYaml . | nindent 8 }}
      {{- end }}
      {{- with .Values.agent.podMonitor.metricRelabelings }}
      metricRelabelings:
        {{- toYaml . | nindent 8 }}
      {{- end }}
{{- end }}

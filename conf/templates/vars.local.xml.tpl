<include>
  <!-- Automatisch erzeugt aus der .env – nicht von Hand bearbeiten -->
  <X-PRE-PROCESS cmd="set" data="sbc_fqdn=${X_SBC_FQDN}"/>
  <X-PRE-PROCESS cmd="set" data="local_ip=${LOCAL_IP_VALUE}"/>
  <X-PRE-PROCESS cmd="set" data="public_ip=${PUBLIC_IP_VALUE}"/>
  <X-PRE-PROCESS cmd="set" data="teams_tls_port=${TEAMS_TLS_PORT}"/>
  <X-PRE-PROCESS cmd="set" data="provider_sip_port=${PROVIDER_SIP_PORT}"/>
  <X-PRE-PROCESS cmd="set" data="provider_tls_port=${PROVIDER_TLS_PORT}"/>
  <X-PRE-PROCESS cmd="set" data="rtp_start_port=${RTP_START_PORT}"/>
  <X-PRE-PROCESS cmd="set" data="rtp_end_port=${RTP_END_PORT}"/>
  <X-PRE-PROCESS cmd="set" data="provider_number_format=${PROVIDER_NUMBER_FORMAT}"/>
  <X-PRE-PROCESS cmd="set" data="default_country_code=${DEFAULT_COUNTRY_CODE}"/>
  <X-PRE-PROCESS cmd="set" data="tls_verify_policy=${TLS_VERIFY_POLICY}"/>
  <X-PRE-PROCESS cmd="set" data="log_level=${LOG_LEVEL}"/>
  <X-PRE-PROCESS cmd="set" data="max_sessions=${MAX_SESSIONS}"/>
  <X-PRE-PROCESS cmd="set" data="block_premium=${BLOCK_PREMIUM}"/>
  <X-PRE-PROCESS cmd="set" data="intl_deny_regex=${INTL_DENY_REGEX}"/>
  <X-PRE-PROCESS cmd="set" data="blocked_prefix_regex=${BLOCKED_PREFIX_REGEX}"/>
  <X-PRE-PROCESS cmd="set" data="max_calls_per_user=${MAX_CALLS_PER_USER}"/>
  <X-PRE-PROCESS cmd="set" data="max_outbound_calls=${MAX_OUTBOUND_CALLS}"/>
  <X-PRE-PROCESS cmd="set" data="max_call_seconds=${MAX_CALL_SECONDS}"/>
  <X-PRE-PROCESS cmd="set" data="recording_regex=${RECORDING_REGEX}"/>
  <X-PRE-PROCESS cmd="set" data="recording_announcement=${RECORDING_ANNOUNCEMENT}"/>
  <X-PRE-PROCESS cmd="set" data="recording_dtmf_key=${RECORDING_DTMF_KEY}"/>
  <X-PRE-PROCESS cmd="set" data="recording_dtmf_numbers=${RECORDING_DTMF_NUMBERS}"/>
  <X-PRE-PROCESS cmd="set" data="recording_announcement_file=${RECORDING_ANNOUNCEMENT_FILE}"/>
  <X-PRE-PROCESS cmd="set" data="recordings_dir=/var/lib/freeswitch-teams/recordings"/>
  <X-PRE-PROCESS cmd="set" data="provider_hold_music=${PROVIDER_HOLD_MUSIC}"/>
  <!--
    Schutz vor RTP-Übernahme (RTP_AUTO_ADJUST), nur für die Provider-Seite. Bewusst andere
    Namen als die Kanalvariablen: Globale Variablen gleichen Namens würden auch für Teams gelten,
    wo ICE die Adresse wählt und SRTP fremde Pakete ohnehin verwirft.
  -->
  <X-PRE-PROCESS cmd="set" data="provider_rtp_autoadj_disable=${RTP_AUTOADJ_DISABLE}"/>
  <X-PRE-PROCESS cmd="set" data="provider_rtp_wait_ms=${RTP_AUTOADJ_WAIT_MS}"/>
  <X-PRE-PROCESS cmd="set" data="provider_rtp_reject=${RTP_NOT_ADVERTISED_REJECT}"/>
  <X-PRE-PROCESS cmd="set" data="esl_password=${X_ESL_PASSWORD}"/>
</include>

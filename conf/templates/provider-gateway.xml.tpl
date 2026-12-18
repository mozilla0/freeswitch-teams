<include>
  <!-- Automatisch erzeugt aus der .env – nicht von Hand bearbeiten -->
  <gateway name="provider">
    <param name="username" value="${X_PROVIDER_USERNAME}"/>
    <param name="password" value="${X_PROVIDER_PASSWORD}"/>
    <param name="realm" value="${X_PROVIDER_REALM}"/>
    <param name="proxy" value="${X_PROVIDER_PROXY}"/>
    <param name="register" value="true"/>
    <param name="register-transport" value="${PROVIDER_TRANSPORT}"/>
    <param name="expire-seconds" value="600"/>
    <param name="retry-seconds" value="30"/>
    <!-- Zielnummer eingehender Anrufe aus dem To-Header übernehmen -->
    <param name="extension" value="auto_to_user"/>
    <param name="extension-in-contact" value="false"/>
    <param name="caller-id-in-from" value="${PROVIDER_CALLER_ID_IN_FROM}"/>
    <param name="ping" value="30"/>
  </gateway>
</include>
